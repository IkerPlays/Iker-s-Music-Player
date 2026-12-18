/* Orden: .lrc al lado, caché, LRCLIB, identificar en iTunes y repetir, NetEase. */
#include "lyrics.h"
#include "library.h"
#include "net.h"
#include <cJSON.h>
#include <math.h>
#include <time.h>

typedef struct {
    uint32_t serial;
    char path[PATH_LEN], title[128], artist[96];
    double duration;
    bool online, refresh;
} Job;

typedef struct {
    float score;
    char *synced, *plain;
    double duration;
    bool instrumental;
} Best;

static Thread thread;
static LightLock lock;
static LightEvent wake;
static volatile bool quit;
static Job next;
static bool pending, fresh;
static Lyrics result;

static const char *str(const cJSON *o, const char *key)
{
    const char *s = cJSON_GetStringValue(cJSON_GetObjectItemCaseSensitive(o, key));
    return s ? s : "";
}

static double num(const cJSON *o, const char *key)
{
    const cJSON *v = cJSON_GetObjectItemCaseSensitive(o, key);
    return cJSON_IsNumber(v) ? v->valuedouble : 0;
}

static bool superseded(const Job *job)
{
    LightLock_Lock(&lock);
    bool other = pending && next.serial != job->serial;
    LightLock_Unlock(&lock);
    return other || quit;
}

static cJSON *get_json(const char *url)
{
    char *text = net_get(url);
    if (!text) return NULL;
    cJSON *json = cJSON_Parse(text);
    free(text);
    return json;
}

static void consider(Best *best, float score, const char *synced, const char *plain, double duration, bool instrumental)
{
    if (score < SCORE_ACCEPT) return;
    if (!*synced && !*plain && !instrumental) return;
    /* Sincronizada gana a parecida sin sincronizar. */
    float value = score + (*synced ? 0.2f : 0);
    if (value <= best->score) return;
    free(best->synced);
    free(best->plain);
    best->score = value;
    best->synced = *synced ? strdup(synced) : NULL;
    best->plain = *plain ? strdup(plain) : NULL;
    best->duration = duration;
    best->instrumental = instrumental;
}

static void lrclib(const Job *job, const Query *q, bool freeText, Best *best)
{
    char url[900], a[300], b[300];
    if (freeText) {
        char both[240];
        snprintf(both, sizeof(both), "%s %s", q->artist, q->title);
        net_escape(both, a, sizeof(a));
        snprintf(url, sizeof(url), "https://lrclib.net/api/search?q=%s", a);
    } else {
        net_escape(q->title, a, sizeof(a));
        net_escape(q->artist, b, sizeof(b));
        snprintf(url, sizeof(url), "https://lrclib.net/api/search?track_name=%s%s%s", a, *b ? "&artist_name=" : "", b);
    }
    cJSON *list = get_json(url);
    const cJSON *item;
    cJSON_ArrayForEach(item, list) {
        float score = text_score(q, str(item, "trackName"), str(item, "artistName"), job->duration, num(item, "duration"));
        consider(best, score, str(item, "syncedLyrics"), str(item, "plainLyrics"), num(item, "duration"),
                 cJSON_IsTrue(cJSON_GetObjectItemCaseSensitive(item, "instrumental")));
    }
    cJSON_Delete(list);
}

/* Averigua el nombre real de una canción acortada o mal etiquetada. */
static bool identify(const Job *job, const Query *q, Query *found)
{
    char term[240], a[700], url[900];
    snprintf(term, sizeof(term), "%s %s", q->artist, q->title);
    net_escape(term, a, sizeof(a));
    snprintf(url, sizeof(url), "https://itunes.apple.com/search?media=music&entity=song&limit=8&term=%s", a);
    cJSON *json = get_json(url);
    float top = 0;
    const cJSON *item;
    cJSON_ArrayForEach(item, cJSON_GetObjectItemCaseSensitive(json, "results")) {
        float score = text_score(q, str(item, "trackName"), str(item, "artistName"), job->duration,
                                 num(item, "trackTimeMillis") / 1000.0);
        if (score > top) {
            top = score;
            snprintf(found->title, sizeof(found->title), "%s", str(item, "trackName"));
            snprintf(found->artist, sizeof(found->artist), "%s", str(item, "artistName"));
        }
    }
    cJSON_Delete(json);
    return top >= SCORE_ACCEPT;
}

/* Títulos sueltos y genéricos ("Random"): de las canciones con ese nombre en Deezer, solo las que
 * duran lo mismo que el archivo (±6 s) dan el artista probable. */
static void by_duration(const Job *job, const Query *q, Best *best)
{
    char term[200], a[600], url[700];
    snprintf(term, sizeof(term), "track:\"%s\"", q->title);
    net_escape(term, a, sizeof(a));
    snprintf(url, sizeof(url), "https://api.deezer.com/search?limit=50&q=%s", a);
    cJSON *json = get_json(url);
    Query likely[3];
    int n = 0;
    const cJSON *item;
    cJSON_ArrayForEach(item, cJSON_GetObjectItemCaseSensitive(json, "data")) {
        const char *who = str(cJSON_GetObjectItemCaseSensitive(item, "artist"), "name");
        if (!*who || n == 3 || fabs(num(item, "duration") - job->duration) > 6.0) continue;
        if (text_similarity(q->title, str(item, "title")) < 0.92f) continue;
        bool seen = false;
        for (int i = 0; i < n; i++) seen |= text_similarity(likely[i].artist, who) > 0.9f;
        if (seen) continue;
        snprintf(likely[n].title, sizeof(likely[n].title), "%s", str(item, "title"));
        snprintf(likely[n].artist, sizeof(likely[n].artist), "%s", who);
        n++;
    }
    cJSON_Delete(json);
    for (int i = 0; i < n && best->score < 1.04f; i++) lrclib(job, &likely[i], false, best);
}

static void netease(const Job *job, const Query *q, Best *best)
{
    char term[240], a[700], url[900];
    snprintf(term, sizeof(term), "%s %s", q->title, q->artist);
    net_escape(term, a, sizeof(a));
    snprintf(url, sizeof(url), "https://music.163.com/api/search/get?type=1&limit=6&s=%s", a);
    cJSON *json = get_json(url);
    double id = 0, duration = 0;
    float top = 0;
    const cJSON *song;
    cJSON_ArrayForEach(song, cJSON_GetObjectItemCaseSensitive(cJSON_GetObjectItemCaseSensitive(json, "result"), "songs")) {
        const cJSON *artist = cJSON_GetArrayItem(cJSON_GetObjectItemCaseSensitive(song, "artists"), 0);
        float score = text_score(q, str(song, "name"), str(artist, "name"), job->duration, num(song, "duration") / 1000.0);
        if (score > top) top = score, id = num(song, "id"), duration = num(song, "duration") / 1000.0;
    }
    cJSON_Delete(json);
    if (top < SCORE_ACCEPT || !id) return;
    snprintf(url, sizeof(url), "https://music.163.com/api/song/lyric?lv=1&id=%.0f", id);
    json = get_json(url);
    const char *lrc = str(cJSON_GetObjectItemCaseSensitive(json, "lrc"), "lyric");
    Lrc check;
    if (lrc_parse(lrc, &check)) consider(best, top, lrc, "", duration, false);
    lrc_free(&check);
    cJSON_Delete(json);
}

static char *read_text(const char *path)
{
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    char *text = malloc(64 * 1024);
    if (text) text[fread(text, 1, 64 * 1024 - 1, f)] = 0;
    fclose(f);
    return text;
}

static void write_text(const char *path, const char *head, const char *text)
{
    FILE *f = fopen(path, "wb");
    if (!f) return;
    fputs(head, f);
    fputs(text, f);
    fclose(f);
}

/* Texto sin tiempos: una línea por renglón. */
static void plain_lines(const char *text, Lrc *out)
{
    size_t size = strlen(text) * 2 + 4096;
    char *stamped = malloc(size);
    if (!stamped) return;
    size_t n = 0;
    while (*text && n + 16 < size) {
        const char *eol = strchr(text, '\n');
        size_t len = eol ? (size_t)(eol - text) : strlen(text);
        int wrote = snprintf(stamped + n, size - n, "[00:00]%.*s\n", (int)len, text);
        if (wrote < 0 || (size_t)wrote >= size - n) break;
        n += (size_t)wrote;
        text += len + (eol != NULL);
    }
    stamped[n] = 0;
    lrc_parse(stamped, out);
    free(stamped);
}

static void publish(const Job *job, Lyrics *found)
{
    found->serial = job->serial;
    LightLock_Lock(&lock);
    if (fresh) lrc_free(&result.lrc);
    result = *found;
    fresh = true;
    LightLock_Unlock(&lock);
}

/* La caché guarda "S duración", "P duración", "I" o "N fecha" en la primera línea. */
static bool from_text(const Job *job, const char *text, Lyrics *out)
{
    char kind = text[0];
    const char *body = strchr(text, '\n');
    body = body ? body + 1 : "";
    double theirs = 0;
    sscanf(text + 1, "%lf", &theirs);
    if (kind == 'S' && lrc_parse(body, &out->lrc)) out->status = LYRICS_SYNCED;
    else if (kind == 'P') plain_lines(body, &out->lrc), out->status = LYRICS_PLAIN;
    else if (kind == 'I') out->status = LYRICS_INSTRUMENTAL;
    else if (kind == 'N' && time(NULL) - (time_t)theirs < 86400) out->status = LYRICS_MISSING;
    else return false;
    out->cut = kind == 'S' && theirs > 0 && job->duration > 0 && theirs - job->duration > 12;
    return true;
}

static void search(const Job *job)
{
    Lyrics out = { .status = LYRICS_SEARCHING };
    char path[PATH_LEN], cache[PATH_LEN];

    snprintf(path, sizeof(path), "%s", job->path);
    char *dot = strrchr(path, '.');
    if (dot) snprintf(dot, sizeof(path) - (size_t)(dot - path), ".lrc");
    char *text = read_text(path);
    if (text && lrc_parse(text, &out.lrc)) {
        out.status = LYRICS_SYNCED;
        free(text);
        publish(job, &out);
        return;
    }
    free(text);

    snprintf(cache, sizeof(cache), LYRICS_DIR "/%08lx.txt", (unsigned long)path_hash(job->path));
    text = job->refresh ? NULL : read_text(cache);
    if (text && from_text(job, text, &out)) {
        free(text);
        publish(job, &out);
        return;
    }
    free(text);
    if (!job->online) {
        out.status = LYRICS_MISSING;
        publish(job, &out);
        return;
    }
    publish(job, &out); /* "buscando" */

    const char *name = strrchr(job->path, '/');
    Query q[MAX_QUERIES];
    int count = text_queries(job->title, job->artist, name ? name + 1 : job->path, q);
    Best best = { 0 };
    bool reached = false;
    /* Sin artista, lo más probable es la versión original, no una versión de otro grupo. */
    bool nameless = count > 0;
    for (int i = 0; i < count; i++) nameless &= !*q[i].artist;
    Query original;
    if (nameless && !superseded(job) && identify(job, &q[0], &original)) {
        reached = true;
        memmove(q + 1, q, (size_t)(count < MAX_QUERIES ? count : MAX_QUERIES - 1) * sizeof(Query));
        q[0] = original;
        if (count < MAX_QUERIES) count++;
    }
    /* Con una letra sincronizada y fiable (0.84 + 0.2 de sincronizada) se deja de buscar. */
    for (int i = 0; i < count && i < 8 && best.score < 1.04f && !superseded(job); i++) {
        lrclib(job, &q[i], false, &best);
        if (best.score < 1.04f && *q[i].artist) lrclib(job, &q[i], true, &best);
    }
    Query real;
    if (best.score < 1.0f && count && !superseded(job) && identify(job, &q[0], &real)) {
        reached = true;
        lrclib(job, &real, false, &best);
    }
    if (best.score < 1.04f && job->duration > 0 && !superseded(job)) {
        for (int i = 0; i < count; i++) {
            char n[160];
            text_normalize(q[i].title, n, sizeof(n));
            int words = 1;
            for (char *p = n; *p; p++) words += *p == ' ';
            if (!*q[i].artist && words <= 3) {
                by_duration(job, &q[i], &best);
                break;
            }
        }
    }
    if (best.score < 1.0f && count && !superseded(job)) netease(job, &q[0], &best);
    if (superseded(job)) goto done;

    char head[64] = "";
    if (best.synced) {
        snprintf(head, sizeof(head), "S %.0f\n", best.duration);
        write_text(cache, head, best.synced);
    } else if (best.plain) {
        snprintf(head, sizeof(head), "P %.0f\n", best.duration);
        write_text(cache, head, best.plain);
    } else if (best.instrumental) {
        write_text(cache, "I\n", "");
    }
    out = (Lyrics){ .status = LYRICS_MISSING };
    if (best.score > 0) {
        text = read_text(cache);
        if (text) from_text(job, text, &out);
        free(text);
    } else {
        /* Solo se apunta el fallo si había conexión. */
        char *probe = reached ? NULL : net_get("https://lrclib.net/api/search?q=a");
        if (reached || probe) {
            snprintf(head, sizeof(head), "N %lld\n", (long long)time(NULL));
            write_text(cache, head, "");
        }
        free(probe);
    }
    publish(job, &out);
done:
    free(best.synced);
    free(best.plain);
}

static void run(void *arg)
{
    (void)arg;
    while (!quit) {
        LightEvent_Wait(&wake);
        for (;;) {
            Job job;
            LightLock_Lock(&lock);
            bool have = pending;
            if (have) job = next;
            pending = false;
            LightLock_Unlock(&lock);
            if (!have || quit) break;
            search(&job);
        }
    }
}

bool lyrics_init(void)
{
    LightLock_Init(&lock);
    LightEvent_Init(&wake, RESET_ONESHOT);
    s32 priority = 0x30;
    svcGetThreadPriority(&priority, CUR_THREAD_HANDLE);
    thread = threadCreate(run, NULL, 128 * 1024, priority + 1, -2, false);
    return thread != NULL;
}

void lyrics_exit(void)
{
    if (!thread) return;
    quit = true;
    LightEvent_Signal(&wake);
    threadJoin(thread, U64_MAX);
    threadFree(thread);
    thread = NULL;
}

void lyrics_request(uint32_t serial, const char *path, const char *title, const char *artist,
                    int duration_ms, bool online, bool refresh)
{
    LightLock_Lock(&lock);
    next = (Job){ .serial = serial, .duration = duration_ms / 1000.0, .online = online, .refresh = refresh };
    snprintf(next.path, sizeof(next.path), "%s", path);
    snprintf(next.title, sizeof(next.title), "%s", title);
    snprintf(next.artist, sizeof(next.artist), "%s", artist);
    pending = true;
    LightLock_Unlock(&lock);
    LightEvent_Signal(&wake);
}

bool lyrics_take(Lyrics *out)
{
    LightLock_Lock(&lock);
    bool have = fresh;
    if (have) *out = result, fresh = false;
    LightLock_Unlock(&lock);
    return have;
}
