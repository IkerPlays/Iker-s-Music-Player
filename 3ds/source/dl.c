#include "dl.h"
#include "library.h"
#include "playlist.h"
#include <stdarg.h>
#include <strings.h>
#include "net.h"
#include <cJSON.h>
#include <sys/stat.h>

#define QUEUE_MAX 24
#define POLL_MS 2000
#define IDLE_LIMIT_S 420
#define KEY_MAX 160

typedef enum { C_NONE, C_SEARCH, C_TRACKS, C_LINK, C_CHECK } Cmd;

static Thread thread;
static LightLock lock;
static LightEvent wake;
static volatile bool quitting, cancelling;
static Cmd cmd;
static char cmdText[PATH_LEN];
static DlState state;
static DlTrack queue[QUEUE_MAX];
static int queueCount;
static char baseUrl[200], apiKey[KEY_MAX];

static char **files;
static int fileCount, fileCap;
static char planName[PL_NAME];
static char **planPaths;
static int planCount;
static bool planReady;

/* ---- ajustes ---- */

static void config_write(void)
{
    FILE *f = fopen(DATA_DIR "/download.cfg", "w");
    if (!f) return;
    fprintf(f, "url=%s\nkey=%s\n", baseUrl, apiKey);
    fclose(f);
}

static void config_read(void)
{
    FILE *f = fopen(DATA_DIR "/download.cfg", "r");
    if (!f) return;
    char line[300];
    while (fgets(line, sizeof(line), f)) {
        line[strcspn(line, "\r\n")] = 0;
        if (!strncmp(line, "url=", 4)) {
            char clean[200];
            if (dl_base_url(line + 4, clean, sizeof(clean))) snprintf(baseUrl, sizeof(baseUrl), "%s", clean);
        } else if (!strncmp(line, "key=", 4) && strlen(line + 4) < KEY_MAX) {
            snprintf(apiKey, sizeof(apiKey), "%s", line + 4);
        }
    }
    fclose(f);
}

bool dl_configured(void) { return *baseUrl && strlen(apiKey) >= 24; }
const char *dl_url(void) { return baseUrl; }
bool dl_has_key(void) { return *apiKey != 0; }

bool dl_set_url(const char *url)
{
    char clean[200];
    if (!dl_base_url(url, clean, sizeof(clean))) return false;
    snprintf(baseUrl, sizeof(baseUrl), "%s", clean);
    config_write();
    return true;
}

void dl_set_key(const char *key)
{
    char tmp[KEY_MAX];
    size_t n = 0;
    for (; key && *key && n + 1 < sizeof(tmp); key++)
        if ((unsigned char)*key > 32) tmp[n++] = *key;
    tmp[n] = 0;
    snprintf(apiKey, sizeof(apiKey), "%s", tmp);
    config_write();
}

/* ---- estado ---- */

static void say(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
static void say(const char *fmt, ...)
{
    va_list ap;
    LightLock_Lock(&lock);
    va_start(ap, fmt);
    vsnprintf(state.status, sizeof(state.status), fmt, ap);
    va_end(ap);
    LightLock_Unlock(&lock);
}

static void set_percent(int p)
{
    LightLock_Lock(&lock);
    state.percent = p;
    LightLock_Unlock(&lock);
}

static void set_busy(bool busy)
{
    LightLock_Lock(&lock);
    state.busy = busy;
    if (!busy) state.percent = -1;
    LightLock_Unlock(&lock);
}

DlState dl_state(void)
{
    LightLock_Lock(&lock);
    DlState copy = state;
    copy.queued = queueCount;
    LightLock_Unlock(&lock);
    return copy;
}

static void add_file(const char *path)
{
    LightLock_Lock(&lock);
    if (fileCount == fileCap) {
        int next = fileCap ? fileCap * 2 : 8;
        char **grown = realloc(files, (size_t)next * sizeof(char *));
        if (grown) files = grown, fileCap = next;
    }
    if (fileCount < fileCap) {
        char *copy = strdup(path);
        if (copy) files[fileCount++] = copy;
    }
    state.filesSerial++;
    LightLock_Unlock(&lock);
}

int dl_take_files(char ***paths)
{
    LightLock_Lock(&lock);
    int n = fileCount;
    *paths = files;
    files = NULL;
    fileCount = fileCap = 0;
    LightLock_Unlock(&lock);
    return n;
}

bool dl_take_playlist(char *name, size_t size, char ***paths, int *count)
{
    LightLock_Lock(&lock);
    bool ready = planReady;
    if (ready) {
        snprintf(name, size, "%s", planName);
        *paths = planPaths;
        *count = planCount;
        planPaths = NULL;
        planCount = 0;
        planReady = false;
    }
    LightLock_Unlock(&lock);
    return ready;
}

/* ---- API ---- */

static void url_for(char *out, size_t size, const char *path)
{
    snprintf(out, size, "%s%s", baseUrl, path);
}

/* Llama a la API y deja en `error` por qué falló (vacío si todo fue bien). */
static char *api(const char *method, const char *path, const char *body, long *status, char *error, size_t errorSize)
{
    char url[600];
    url_for(url, sizeof(url), path);
    long code = 0;
    char *reply = net_api(method, url, apiKey, body, &code);
    if (status) *status = code;
    error[0] = 0;
    if (!reply) {
        snprintf(error, errorSize, "%s", dl_http_message(0));
        return NULL;
    }
    if (dl_is_offline(code, reply)) {
        LightLock_Lock(&lock);
        state.online = false;
        LightLock_Unlock(&lock);
        snprintf(error, errorSize, "%s", dl_http_message(503));
    } else if (code < 200 || code >= 300) {
        cJSON *j = cJSON_Parse(reply);
        const cJSON *m = j ? cJSON_GetObjectItemCaseSensitive(j, "error") : NULL;
        snprintf(error, errorSize, "%s", cJSON_IsString(m) && m->valuestring && code != 401 ? m->valuestring : dl_http_message(code));
        cJSON_Delete(j);
    }
    if (*error) {
        free(reply);
        return NULL;
    }
    return reply;
}

static void make_dirs(const char *path)
{
    char tmp[PATH_LEN];
    snprintf(tmp, sizeof(tmp), "%s", path);
    for (char *p = tmp + 6; *p; p++) /* después de «sdmc:/» */
        if (*p == '/') {
            *p = 0;
            mkdir(tmp, 0777);
            *p = '/';
        }
    mkdir(tmp, 0777);
}

static void progress_cb(int percent) { set_percent(percent); }

/* ---- acciones ---- */

static void do_check(void)
{
    char err[160];
    say("Comprobando el servidor…");
    char *r = api("GET", "/api/server/status", NULL, NULL, err, sizeof(err));
    if (!r) {
        say("%s", err);
        return;
    }
    cJSON *j = cJSON_Parse(r);
    const cJSON *s = j ? cJSON_GetObjectItemCaseSensitive(j, "status") : NULL;
    bool on = cJSON_IsString(s) && !strcmp(s->valuestring, "online");
    cJSON_Delete(j);
    free(r);
    LightLock_Lock(&lock);
    state.online = on;
    LightLock_Unlock(&lock);
    say(on ? "Servidor encendido. Ya puedes buscar y bajar." : "El servidor de descargas está apagado.");
}

static void do_search(const char *query)
{
    char esc[400], path[500], err[160];
    net_escape(query, esc, sizeof(esc));
    snprintf(path, sizeof(path), "/api/search/spotify?q=%s", esc);
    say("Buscando «%s» en Spotify…", query);
    char *r = api("GET", path, NULL, NULL, err, sizeof(err));
    if (!r) {
        say("%s", err);
        return;
    }
    DlTrack found[DL_MAX_RESULTS];
    int n = dl_parse_search(r, found, DL_MAX_RESULTS);
    free(r);
    LightLock_Lock(&lock);
    state.online = true;
    memcpy(state.results, found, sizeof(DlTrack) * (size_t)n);
    state.resultCount = n;
    state.resultsSerial++;
    LightLock_Unlock(&lock);
    say(n ? "%d resultados. Toca uno para bajarlo." : "Spotify no encontró nada con ese texto.", n);
}

/* Crea el trabajo y espera a que termine. Devuelve el trabajo completo (JSON, free) o NULL. */
static char *run_job(const char *link, bool spotify, DlJob *job, const char *label)
{
    char err[160], body[480];
    snprintf(body, sizeof(body), "{\"url\":\"%s\"}", link);
    say("Pidiendo «%s» al servidor…", label);
    char *r = api("POST", spotify ? "/api/download/spotify" : "/api/download/youtube-music", body, NULL, err, sizeof(err));
    if (!r) {
        say("%s", err);
        return NULL;
    }
    bool ok = dl_parse_job(r, job);
    free(r);
    if (!ok) {
        say("Respuesta rara del servidor");
        return NULL;
    }
    int idle = 0, last = -1;
    char path[80];
    snprintf(path, sizeof(path), "/api/jobs/%s", job->id);
    for (;;) {
        if (cancelling || quitting) {
            char ignore[160];
            free(api("DELETE", path, NULL, NULL, ignore, sizeof(ignore)));
            say("Cancelado");
            return NULL;
        }
        svcSleepThread((s64)POLL_MS * 1000000LL);
        char *j = api("GET", path, NULL, NULL, err, sizeof(err));
        if (!j) {
            if (++idle * POLL_MS / 1000 > 60) {
                say("%s", err);
                return NULL;
            }
            continue;
        }
        DlJob cur;
        if (!dl_parse_job(j, &cur)) {
            free(j);
            if (++idle * POLL_MS / 1000 > 60) {
                say("Respuesta rara del servidor");
                return NULL;
            }
            continue;
        }
        if (cur.status == DLJ_COMPLETED) {
            *job = cur;
            return j;
        }
        if (cur.status == DLJ_FAILED || cur.status == DLJ_CANCELLED) {
            say("%s", *cur.error ? cur.error : cur.status == DLJ_FAILED ? "La descarga falló" : "La descarga se canceló");
            free(j);
            return NULL;
        }
        int mark = cur.processed * 1000 + cur.progress;
        idle = mark != last ? 0 : idle + 1;
        last = mark;
        if (idle * POLL_MS / 1000 > IDLE_LIMIT_S) {
            say("El servidor no avanza; se deja de esperar");
            free(j);
            return NULL;
        }
        if (cur.total > 0) say("Preparando en el PC: %d de %d", cur.processed, cur.total);
        else say("Leyendo la lista en el PC…");
        set_percent(cur.total > 0 ? cur.processed * 100 / cur.total : -1);
        free(j);
    }
}

#define SLICE_BYTES (512L * 1024L)
#define SLICE_TRIES 4

/* Baja el archivo por trozos de 512 KB: cada trozo se reintenta y un corte no obliga a empezar de cero.
 * Los trozos son lo que hace posible bajar por Netlify (sus funciones mueren a los 10 s). */
static bool fetch_file(const char *jobId, int index, const char *dest, long bytes)
{
    char url[300], slice[PATH_LEN + 8];
    snprintf(url, sizeof(url), "%s/api/jobs/%s/file?index=%d", baseUrl, jobId, index);
    snprintf(slice, sizeof(slice), "%s.part", dest);
    set_percent(0);
    if (bytes <= 0) { /* tamaño desconocido: una sola petición */
        long status = 0;
        bool ok = net_download_api(url, apiKey, dest, progress_cb, &status);
        if (!ok) say("No se pudo bajar el archivo (%s)", status ? (status == 413 ? "demasiado grande" : dl_http_message(status)) : "conexión");
        return ok;
    }
    FILE *out = fopen(dest, "wb");
    if (!out) {
        say("No se pudo crear el archivo");
        return false;
    }
    long offset = 0, status = 0;
    bool ok = true;
    while (ok && offset < bytes && !cancelling && !quitting) {
        long last = offset + SLICE_BYTES - 1;
        if (last >= bytes) last = bytes - 1;
        bool got = false;
        for (int attempt = 0; attempt < SLICE_TRIES && !got && !cancelling && !quitting; attempt++) {
            if (attempt) svcSleepThread((s64)attempt * 1500000000LL);
            got = net_download_api_range(url, apiKey, slice, offset, last, NULL, &status);
            if (!got && status && status != 0 && status < 500 && status != 429) break; /* clave mala, no existe…: no se repite */
        }
        if (!got) {
            ok = false;
            break;
        }
        FILE *in = fopen(slice, "rb");
        if (!in) {
            ok = false;
            break;
        }
        char chunk[4096];
        size_t n, total = 0;
        while ((n = fread(chunk, 1, sizeof(chunk), in)) > 0) {
            if (fwrite(chunk, 1, n, out) != n) ok = false;
            total += n;
        }
        fclose(in);
        remove(slice);
        if (status == 200 && offset > 0) ok = false; /* a mitad de archivo no se puede aceptar uno entero */
        if (status == 200) { /* el servidor ignoró Range: llegó el archivo entero, no hay más trozos */
            offset = bytes;
            break;
        }
        if (total == 0) ok = false;
        offset += (long)total;
        set_percent((int)(offset * 100 / bytes));
    }
    if (fclose(out)) ok = false;
    if (!ok || offset < bytes) {
        remove(dest);
        remove(slice);
        if (!cancelling && !quitting) say("No se pudo bajar el archivo (%s)", status ? (status == 413 ? "demasiado grande" : dl_http_message(status)) : "conexión");
        return false;
    }
    return true;
}

static void music_dir(char *out, size_t size, const char *sub)
{
    snprintf(out, size, "%s/Descargas%s%s", g_config.music, *sub ? "/" : "", sub);
    make_dirs(out);
}

static void do_track(const DlTrack *t)
{
    DlJob job;
    char label[200];
    snprintf(label, sizeof(label), "%s - %s", t->artist, t->title);
    char *json = run_job(t->url, true, &job, label);
    if (!json) return;
    char dir[PATH_LEN], base[160], dest[PATH_LEN], rel[400];
    long bytes = 0;
    if (job.fileCount < 1 || !dl_job_file(json, 0, rel, sizeof(rel), &bytes)) {
        say("El servidor no devolvió ningún archivo de «%s»", t->title);
        free(json);
        return;
    }
    /* La extensión la decide el servidor (mp3 casi siempre); solo se aceptan formatos de audio conocidos. */
    const char *ext = strrchr(rel, '.');
    if (!ext || (strcasecmp(ext, ".mp3") && strcasecmp(ext, ".m4a") && strcasecmp(ext, ".ogg") && strcasecmp(ext, ".opus") && strcasecmp(ext, ".flac") && strcasecmp(ext, ".wav"))) ext = ".mp3";
    music_dir(dir, sizeof(dir), "");
    dl_safe_name(*t->artist ? label : t->title, base, sizeof(base));
    snprintf(dest, sizeof(dest), "%s/%s%s", dir, base, ext);
    say("Bajando «%s»…", t->title);
    if (fetch_file(job.id, 0, dest, bytes)) {
        add_file(dest);
        say("Listo: %s", t->title);
    }
    free(json);
}

static void do_link(const char *link)
{
    char clean[300];
    bool spotify = true;
    if (!dl_detect_link(link, clean, sizeof(clean), &spotify)) {
        say("Ese enlace no es de Spotify ni de YouTube Music");
        return;
    }
    DlJob job;
    char *json = run_job(clean, spotify, &job, "tu lista");
    if (!json) return;
    char name[PL_NAME], folder[120], dir[PATH_LEN];
    dl_safe_name(*job.name ? job.name : "Lista", folder, sizeof(folder));
    snprintf(name, sizeof(name), "%.*s", PL_NAME - 1, *job.name ? job.name : "Lista");
    music_dir(dir, sizeof(dir), folder);
    char **got = calloc((size_t)(job.fileCount + 1), sizeof(char *));
    int n = 0;
    for (int i = 0; got && i < job.fileCount && !cancelling && !quitting; i++) {
        char rel[400], dest[PATH_LEN];
        long bytes = 0;
        if (!dl_job_file(json, i, rel, sizeof(rel), &bytes)) continue;
        /* Las subcarpetas del servidor (Artista/Año - Álbum) se aplanan: en la consola basta con una carpeta. */
        const char *leaf = strrchr(rel, '/');
        leaf = leaf ? leaf + 1 : rel;
        snprintf(dest, sizeof(dest), "%s/%s", dir, leaf);
        say("Bajando %d de %d…", i + 1, job.fileCount);
        if (!fetch_file(job.id, i, dest, bytes)) continue; /* una canción que falla no corta la lista */
        add_file(dest);
        char *copy = strdup(dest);
        if (copy) got[n++] = copy;
    }
    free(json);
    if (n > 0) {
        LightLock_Lock(&lock);
        for (int i = 0; i < planCount; i++) free(planPaths[i]);
        free(planPaths);
        planPaths = got;
        planCount = n;
        snprintf(planName, sizeof(planName), "%s", name);
        planReady = true;
        LightLock_Unlock(&lock);
        say("Listo: «%s» con %d canciones", name, n);
    } else {
        free(got);
        if (cancelling) say("Cancelado");
    }
}

/* ---- hilo ---- */

static void run(void *arg)
{
    (void)arg;
    while (!quitting) {
        LightEvent_Wait(&wake);
        if (quitting) break;
        LightLock_Lock(&lock);
        Cmd c = cmd;
        char text[PATH_LEN];
        snprintf(text, sizeof(text), "%s", cmdText);
        cmd = C_NONE;
        LightLock_Unlock(&lock);
        if (c == C_NONE) continue;
        cancelling = false;
        set_busy(true);
        if (c == C_SEARCH) do_search(text);
        else if (c == C_CHECK) do_check();
        else if (c == C_LINK) do_link(text);
        /* Las canciones en cola se bajan una por una; entran también las que llegaron mientras se hacía otra cosa.
           Se pasa a «libre» en el mismo momento en que se comprueba que ya no queda ninguna, para no perder ninguna. */
        for (;;) {
            LightLock_Lock(&lock);
            bool any = queueCount > 0 && !cancelling && !quitting;
            DlTrack t;
            if (any) {
                t = queue[0];
                memmove(&queue[0], &queue[1], (size_t)(queueCount - 1) * sizeof(DlTrack));
                queueCount--;
            } else {
                queueCount = 0;
                state.busy = false;
                state.percent = -1;
            }
            LightLock_Unlock(&lock);
            if (!any) break;
            do_track(&t);
        }
    }
}

static void post(Cmd c, const char *text)
{
    LightLock_Lock(&lock);
    if (state.busy || cmd != C_NONE) {
        LightLock_Unlock(&lock);
        return;
    }
    cmd = c;
    snprintf(cmdText, sizeof(cmdText), "%s", text ? text : "");
    state.busy = true; /* ya no se aceptan más órdenes hasta que acabe */
    LightLock_Unlock(&lock);
    LightEvent_Signal(&wake);
}

void dl_search(const char *query) { if (dl_configured()) post(C_SEARCH, query); }
void dl_get_link(const char *link) { if (dl_configured()) post(C_LINK, link); }
void dl_check_server(void) { if (dl_configured()) post(C_CHECK, ""); }

bool dl_queue_track(const DlTrack *track)
{
    if (!dl_configured()) return false;
    LightLock_Lock(&lock);
    bool running = state.busy;
    bool full = queueCount >= QUEUE_MAX;
    bool dup = false;
    for (int i = 0; i < queueCount; i++) dup |= !strcmp(queue[i].id, track->id);
    if (!full && !dup) queue[queueCount++] = *track;
    bool wasIdle = !running && cmd == C_NONE;
    if (wasIdle && !full && !dup) {
        cmd = C_TRACKS;
        state.busy = true;
    }
    LightLock_Unlock(&lock);
    if (full || dup) return false;
    if (wasIdle) LightEvent_Signal(&wake);
    return true;
}

void dl_cancel(void)
{
    cancelling = true;
    LightLock_Lock(&lock);
    queueCount = 0;
    LightLock_Unlock(&lock);
}

void dl_init(void)
{
    LightLock_Init(&lock);
    LightEvent_Init(&wake, RESET_ONESHOT);
    state.percent = -1;
    config_read();
    s32 priority = 0x30;
    svcGetThreadPriority(&priority, CUR_THREAD_HANDLE);
    thread = threadCreate(run, NULL, 128 * 1024, priority + 1, -2, false);
}

void dl_exit(void)
{
    quitting = true;
    cancelling = true;
    LightEvent_Signal(&wake);
    if (thread) {
        threadJoin(thread, U64_MAX);
        threadFree(thread);
        thread = NULL;
    }
    for (int i = 0; i < fileCount; i++) free(files[i]);
    free(files);
    for (int i = 0; i < planCount; i++) free(planPaths[i]);
    free(planPaths);
}
