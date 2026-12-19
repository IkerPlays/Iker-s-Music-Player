#include "core.h"
#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---- LRC ---- */

static bool stamp(const char *s, const char *end, int *ms)
{
    int min = 0, digits = 0;
    while (s < end && isdigit((unsigned char)*s) && digits < 5) min = min * 10 + (*s++ - '0'), digits++;
    if (!digits || min > 9999 || s >= end || *s++ != ':') return false;
    char buf[16];
    size_t n = (size_t)(end - s);
    if (!n || n >= sizeof(buf)) return false;
    memcpy(buf, s, n);
    buf[n] = 0;
    for (char *p = buf; *p; p++)
        if (*p == ':') *p = '.';
    char *stop;
    double sec = strtod(buf, &stop);
    if (*stop || sec < 0 || sec >= 60) return false;
    *ms = min * 60000 + (int)(sec * 1000 + 0.5);
    return true;
}

static int by_time(const void *a, const void *b)
{
    const LrcLine *x = a, *y = b;
    return (x->ms > y->ms) - (x->ms < y->ms);
}

bool lrc_parse(const char *text, Lrc *out)
{
    out->lines = NULL;
    out->count = 0;
    int capacity = 0, offset = 0;
    while (text && *text) {
        const char *eol = strchr(text, '\n');
        const char *end = eol ? eol : text + strlen(text);
        const char *p = text;
        int stamps[16], n = 0;
        while (p < end && *p == '[') {
            const char *close = memchr(p, ']', (size_t)(end - p));
            if (!close) break;
            int ms;
            if (stamp(p + 1, close, &ms)) {
                if (n < 16) stamps[n++] = ms;
            } else if (!strncmp(p + 1, "offset:", 7)) {
                offset = atoi(p + 8), offset = offset > 3600000 ? 3600000 : offset < -3600000 ? -3600000 : offset;
            } else if (!memchr(p, ':', (size_t)(close - p))) {
                break;
            }
            p = close + 1;
        }
        while (p < end && isspace((unsigned char)*p)) p++;
        const char *last = end;
        while (last > p && isspace((unsigned char)last[-1])) last--;
        for (int i = 0; i < n; i++) {
            if (out->count == capacity) {
                capacity = capacity ? capacity * 2 : 64;
                LrcLine *grown = realloc(out->lines, (size_t)capacity * sizeof(*grown));
                if (!grown) return out->count > 0;
                out->lines = grown;
            }
            char *copy = malloc((size_t)(last - p) + 1);
            if (!copy) return out->count > 0;
            memcpy(copy, p, (size_t)(last - p));
            copy[last - p] = 0;
            out->lines[out->count++] = (LrcLine){ stamps[i], copy };
        }
        text = eol ? eol + 1 : NULL;
    }
    for (int i = 0; i < out->count; i++) {
        int ms = out->lines[i].ms - offset;
        out->lines[i].ms = ms < 0 ? 0 : ms;
    }
    if (out->count) qsort(out->lines, (size_t)out->count, sizeof(*out->lines), by_time);
    return out->count > 0;
}

void lrc_free(Lrc *lrc)
{
    for (int i = 0; i < lrc->count; i++) free(lrc->lines[i].text);
    free(lrc->lines);
    lrc->lines = NULL;
    lrc->count = 0;
}

int lrc_active(const Lrc *lrc, int ms)
{
    int lo = 0, hi = lrc->count;
    while (lo < hi) {
        int mid = (lo + hi) / 2;
        if (lrc->lines[mid].ms <= ms) lo = mid + 1;
        else hi = mid;
    }
    return lo - 1;
}

/* ---- títulos ---- */

/* Quita acentos latinos (UTF-8 C3 xx) y deja letras, cifras y un espacio. */
void text_normalize(const char *in, char *out, size_t size)
{
    static const char fold[64] =
        "aaaaaaaceeeeiiiidnooooo ouuuuytsaaaaaaaceeeeiiiidnooooo ouuuuyty";
    size_t n = 0;
    bool space = false;
    for (const unsigned char *p = (const unsigned char *)in; *p && n + 5 < size; p++) {
        unsigned char c = *p;
        char plain = 0;
        if (c == 0xC3 && p[1] >= 0x80 && p[1] <= 0xBF) {
            plain = fold[p[1] - 0x80];
            p++;
        } else if (c == '\'' || c == '`') {
            continue;
        } else if (c >= 0x80) {
            if (space && n) out[n++] = ' ';
            space = false;
            out[n++] = (char)c;
            continue;
        } else if (isalnum(c)) {
            plain = (char)tolower(c);
        }
        if (!plain || plain == ' ') {
            space = true;
            continue;
        }
        if (space && n) out[n++] = ' ';
        space = false;
        out[n++] = plain;
    }
    out[n] = 0;
}

static float levenshtein(const char *a, const char *b)
{
    size_t na = strlen(a), nb = strlen(b);
    if (na > 120) na = 120;
    if (nb > 120) nb = 120;
    int row[121];
    for (size_t j = 0; j <= nb; j++) row[j] = (int)j;
    for (size_t i = 1; i <= na; i++) {
        int diag = row[0];
        row[0] = (int)i;
        for (size_t j = 1; j <= nb; j++) {
            int up = row[j];
            int best = diag + (a[i - 1] != b[j - 1]);
            if (up + 1 < best) best = up + 1;
            if (row[j - 1] + 1 < best) best = row[j - 1] + 1;
            row[j] = best;
            diag = up;
        }
    }
    size_t longest = na > nb ? na : nb;
    return longest ? 1.0f - (float)row[nb] / (float)longest : 0;
}

#define MAX_WORDS 24

typedef struct {
    char buffer[192];
    const char *word[MAX_WORDS];
    int count;
} Words;

static bool digits(const char *w)
{
    return *w && !w[strspn(w, "0123456789")];
}

static bool has_word(const Words *w, const char *word)
{
    for (int i = 0; i < w->count; i++)
        if (!strcmp(w->word[i], word)) return true;
    return false;
}

/* Iguala formas de escribir lo mismo: "BZRP Session 52" y "Bzrp Music Sessions, Vol. 52". */
static void canonical(const char *in, char *out, size_t size, Words *words)
{
    char n[160];
    text_normalize(in, n, sizeof(n));
    bool session = strstr(n, "session") != NULL;
    size_t used = 0, at = 0;
    words->count = 0;
    out[0] = 0;
    for (char *save = NULL, *w = strtok_r(n, " ", &save); w; w = strtok_r(NULL, " ", &save)) {
        if (session && (!strcmp(w, "music") || !strcmp(w, "vol") || !strcmp(w, "volume") || !strcmp(w, "volumen")))
            continue;
        const char *v = !strcmp(w, "bzrp") ? "bizarrap" : !strcmp(w, "sessions") ? "session" : w;
        size_t len = strlen(v);
        if (used + len + 2 >= size || at + len + 1 >= sizeof(words->buffer) || words->count >= MAX_WORDS) break;
        used += (size_t)snprintf(out + used, size - used, "%s%s", used ? " " : "", v);
        memcpy(words->buffer + at, v, len + 1);
        words->word[words->count++] = words->buffer + at;
        at += len + 1;
    }
}

/* -1 si no hay números en los dos; 0 si no comparten ninguno; 1 si sí. */
static int same_numbers(const Words *a, const Words *b)
{
    bool in_a = false, in_b = false;
    for (int i = 0; i < b->count; i++) in_b |= digits(b->word[i]);
    for (int i = 0; i < a->count; i++) {
        if (!digits(a->word[i])) continue;
        in_a = true;
        if (has_word(b, a->word[i])) return 1;
    }
    return in_a && in_b ? 0 : -1;
}

float text_similarity(const char *a, const char *b)
{
    char x[160], y[160];
    Words wx, wy;
    canonical(a, x, sizeof(x), &wx);
    canonical(b, y, sizeof(y), &wy);
    if (!*x || !*y) return 0;
    if (!strcmp(x, y)) return 1;
    float best = levenshtein(x, y);
    size_t nx = strlen(x), ny = strlen(y);
    const char *shortest = nx <= ny ? x : y, *longest = nx <= ny ? y : x;
    size_t ns = nx <= ny ? nx : ny, nl = nx <= ny ? ny : nx;
    /* Nombre cortado al descargar. */
    if (ns >= 6 && !strncmp(longest, shortest, ns)) {
        float prefix = 0.72f + 0.2f * (float)ns / (float)nl;
        if (prefix > best) best = prefix;
    }
    /* Un nombre abreviado cuyas palabras están todas en el largo, con número. */
    const Words *few = wx.count <= wy.count ? &wx : &wy, *many = few == &wx ? &wy : &wx;
    int numbers = same_numbers(&wx, &wy);
    if (numbers == 1 && few->count >= 3) {
        bool all = true;
        for (int i = 0; i < few->count; i++) all &= has_word(many, few->word[i]);
        if (all && best < 0.9f) best = 0.9f;
    }
    /* La 52 no es la 53, por mucho que se parezca el resto. */
    if (numbers == 0 && best > 0.5f) best = 0.5f;
    return best;
}

static const char *const NOISE[] = {
    "official", "oficial", "video", "audio", "lyric", "lyrics", "letra", "visualizer", "hd", "4k",
    "remaster", "remastered", "feat", "ft", "kbps", "sped", "slowed", "reverb", "nightcore", "8d",
    "edit", "acortada", "recortada", "cortada", "version", "full", "short", "con", "prod",
    "dir", "directed", "produced", "visualiser", "animated", "teaser", "premiere", "exclusive", NULL };

static bool is_noise(const char *chunk)
{
    char n[160];
    text_normalize(chunk, n, sizeof(n));
    for (char *save = NULL, *w = strtok_r(n, " ", &save); w; w = strtok_r(NULL, " ", &save))
        for (int i = 0; NOISE[i]; i++)
            if (!strcmp(w, NOISE[i])) return true;
    return false;
}

static void trim(char *s)
{
    size_t n = strlen(s);
    while (n && strchr(" -_|.", s[n - 1])) s[--n] = 0;
    size_t start = strspn(s, " -_|.");
    if (start) memmove(s, s + start, n - start + 1);
}

/* Quita paréntesis con basura (o todos), "feat." y sufijos sueltos. */
static void tidy(const char *in, char *out, size_t size, bool everything)
{
    size_t n = 0;
    for (const char *p = in; *p && n + 1 < size; p++) {
        if (*p == '(' || *p == '[') {
            char close = *p == '(' ? ')' : ']';
            const char *end = strchr(p + 1, close);
            char inner[128];
            size_t len = end ? (size_t)(end - p - 1) : strlen(p + 1);
            if (len >= sizeof(inner)) len = sizeof(inner) - 1;
            memcpy(inner, p + 1, len);
            inner[len] = 0;
            if (!everything && !is_noise(inner))
                n += (size_t)snprintf(out + n, size - n, " %s", inner);
            if (n >= size) n = size - 1;
            if (!end) break;
            p = end;
            continue;
        }
        out[n++] = *p;
    }
    out[n] = 0;
    static const char *const CUT[] = { " feat", " ft.", " ft ", " | ", NULL };
    for (int i = 0; CUT[i]; i++) {
        size_t len = strlen(CUT[i]);
        for (char *p = out + 1; *out && *p; p++)
            if (!strncasecmp(p, CUT[i], len)) { *p = 0; break; }
    }
    static const char *const TAILS[] = {
        "official video", "official audio", "video oficial", "lyrics", "letra", "sped up",
        "slowed", "nightcore", "acortada", "recortada", "cortada", "acortado", "recortado", "cortado", "shortened", "trimmed", "cut", "official", "audio", NULL };
    trim(out);
    for (bool again = true; again;) {
        again = false;
        for (int i = 0; TAILS[i]; i++) {
            size_t len = strlen(TAILS[i]), have = strlen(out);
            if (have > len + 1 && out[have - len - 1] == ' ' && !strcasecmp(out + have - len, TAILS[i])) {
                out[have - len] = 0;
                trim(out);
                again = true;
            }
        }
    }
}

/* IDs de YouTube que añaden yt-dlp y otros: "[rKYkv1-MDKc]". */
static bool looks_like_video_id(const char *s, size_t n)
{
    if (n != 11) return false;
    bool mark = false, lower = false, inner_upper = false;
    for (size_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        if (!(isalnum(c) || c == '-' || c == '_')) return false;
        if (isdigit(c) || c == '-' || c == '_') mark = true;
        if (islower(c)) lower = true;
        if (i > 0 && isupper(c)) inner_upper = true;
    }
    return mark || (lower && inner_upper);
}

static void strip_video_ids(char *s)
{
    char *out = s;
    for (char *p = s; *p;) {
        char *close = *p == '[' ? strchr(p, ']') : NULL;
        if (close && looks_like_video_id(p + 1, (size_t)(close - p - 1))) {
            p = close + 1;
            continue;
        }
        *out++ = *p++;
    }
    *out = 0;
}

/* Palabras de sello, canal, película o vídeo de juego: nunca son el título ni el artista. */
static bool is_label(const char *seg)
{
    static const char *const LABELS[] = {
        "soundtrack", "ost", "records", "recordings", "vevo", "topic", "entertainment", "movie", "trailer",
        "gameplay", "layout", "gdgt", "ffa", "channel", "studios", "network", "films", "pictures", "youtube", "spotify", NULL };
    char n[160];
    text_normalize(seg, n, sizeof(n));
    int count = 0;
    char last[64] = "";
    for (char *save = NULL, *w = strtok_r(n, " ", &save); w; w = strtok_r(NULL, " ", &save)) {
        for (int i = 0; LABELS[i]; i++)
            if (!strcmp(w, LABELS[i])) return true;
        count++;
        snprintf(last, sizeof(last), "%s", w);
    }
    return count >= 2 && !strcmp(last, "music");
}

#define MAX_SEGS 8
typedef struct {
    char text[128];
} Seg;

/* Parte un nombre por " - ", " | " y " : " sin romper lo que va entre paréntesis. */
static int split_segments(const char *in, Seg out[MAX_SEGS])
{
    int count = 0, depth = 0;
    size_t n = 0;
    char cur[128];
    for (const char *p = in;; p++) {
        bool end = !*p;
        bool sep = !end && depth == 0 && p[0] == ' ' && strchr("-|:", p[1]) && p[1] && p[2] == ' ';
        if (end || sep) {
            cur[n] = 0;
            char *a = cur;
            while (*a == ' ') a++;
            size_t len = strlen(a);
            while (len && a[len - 1] == ' ') a[--len] = 0;
            if (len && count < MAX_SEGS) snprintf(out[count++].text, sizeof(out[0].text), "%s", a);
            n = 0;
            if (end) break;
            p += 2; /* " -" ; el espacio de después lo salta el for */
            continue;
        }
        if (strchr("([{", *p)) depth++;
        else if (strchr(")]}", *p) && depth > 0) depth--;
        if (n + 1 < sizeof(cur)) cur[n++] = *p;
    }
    return count;
}

static void clean_name(const char *in, char *out, size_t size)
{
    snprintf(out, size, "%s", in);
    char *dot = strrchr(out, '.');
    if (dot && strlen(dot) <= 5 && !strchr(dot, ' ')) *dot = 0;
    strip_video_ids(out);
    /* Algunas webs de descarga repiten el archivo como "Título_v8". */
    {
        size_t n = strlen(out);
        if (n > 3 && out[n - 1] >= '0' && out[n - 1] <= '9') {
            size_t k = n - 1;
            if (k > 0 && out[k - 1] >= '0' && out[k - 1] <= '9') k--;
            if (k >= 2 && out[k - 1] == 'v' && out[k - 2] == '_') out[k - 2] = 0;
        }
    }
    /* En los títulos de YouTube "|" se guarda como "_": separa partes, no es un espacio. */
    for (char *p = out; *p; p++)
        if (!strncmp(p, " _ ", 3)) p[1] = '|';
    for (char *p = out; *p; p++)
        if (*p == '_') *p = ' ';
    /* "Track 05 - ", "Pista 5. " */
    {
        static const char *const WORDS[] = { "track ", "pista ", "tr. ", "no. ", NULL };
        char *start = out + strspn(out, " ");
        for (int i = 0; WORDS[i]; i++) {
            size_t w = strlen(WORDS[i]);
            if (strncasecmp(start, WORDS[i], w)) continue;
            size_t k = strspn(start + w, "0123456789");
            if (k >= 1 && k <= 3) {
                size_t skip = w + k + strspn(start + w + k, " .-):");
                if (start[skip]) memmove(out, start + skip, strlen(start + skip) + 1);
            }
            break;
        }
    }
    /* "01. Título", "02 - Título" */
    size_t d = strspn(out, "0123456789");
    if (d >= 1 && d <= 3 && (out[d] == '.' || !strncmp(out + d, " - ", 3) || (d == 2 && out[0] == '0'))) {
        size_t skip = d + strspn(out + d, " .-)");
        if (out[skip]) memmove(out, out + skip, strlen(out + skip) + 1);
    }
    static const char *const SITES[] = { "y2mate.com", "spotifydown.com", "snaptik", "ytmp3", "mp3juice", NULL };
    for (int i = 0; SITES[i]; i++)
        for (char *p = out; *p; p++)
            if (!strncasecmp(p, SITES[i], strlen(SITES[i]))) {
                memmove(p, p + strlen(SITES[i]), strlen(p + strlen(SITES[i])) + 1);
                break;
            }
    trim(out);
}

/* "bad guy Billie Eilish" con artista "Billie Eilish": el artista repetido al final no es del título. */
static void drop_repeated_artist(char *title, const char *artist)
{
    int k = 0;
    bool in = false;
    for (const char *p = artist; *p; p++) {
        if (*p == ' ') in = false;
        else if (!in) { in = true; k++; }
    }
    if (k == 0) return;
    char *starts[32];
    int n = 0;
    in = false;
    for (char *p = title; *p && n < 32; p++) {
        if (*p == ' ') in = false;
        else if (!in) { in = true; starts[n++] = p; }
    }
    if (n <= k) return;
    char na[128], nt[128];
    text_normalize(artist, na, sizeof(na));
    text_normalize(starts[n - k], nt, sizeof(nt));
    if (strcmp(na, nt)) return;
    char *cut = starts[n - k];
    while (cut > title && cut[-1] == ' ') cut--;
    *cut = 0;
}

static void add_to(Query *out, int cap, int *count, const char *title_in, const char *artist)
{
    char t[128], k[128], title_buf[128];
    snprintf(title_buf, sizeof(title_buf), "%s", title_in);
    drop_repeated_artist(title_buf, artist);
    const char *title = title_buf;
    text_normalize(title, t, sizeof(t));
    if (strlen(t) < 2 || *count >= cap) return;
    for (int i = 0; i < *count; i++) {
        text_normalize(out[i].title, k, sizeof(k));
        if (!strcmp(k, t) && !strcasecmp(out[i].artist, artist)) return;
    }
    snprintf(out[*count].title, sizeof(out->title), "%s", title);
    snprintf(out[*count].artist, sizeof(out->artist), "%s", artist);
    (*count)++;
}

#define add(out, count, title, artist) add_to(out, 8, count, title, artist)

/* Delante, la forma oficial de un nombre abreviado: la entienden los buscadores. */
static void add_official(Query out[MAX_QUERIES], int *count)
{
    for (int i = 0; i < *count; i++) {
        char c[160];
        Words w;
        canonical(out[i].title, c, sizeof(c), &w);
        if (!has_word(&w, "bizarrap") || !has_word(&w, "session")) continue;
        for (int k = 0; k < w.count; k++) {
            if (!digits(w.word[k])) continue;
            Query q;
            snprintf(q.title, sizeof(q.title), "Bzrp Music Sessions, Vol. %.6s", w.word[k]);
            snprintf(q.artist, sizeof(q.artist), "%s", out[i].artist);
            int keep = *count < MAX_QUERIES ? *count : MAX_QUERIES - 1;
            memmove(out + 1, out, (size_t)keep * sizeof(Query));
            out[0] = q;
            *count = keep + 1;
            return;
        }
    }
}

int text_queries(const char *title, const char *artist, const char *filename, Query out[MAX_QUERIES])
{
    int count = 0, nlate = 0;
    Query late[MAX_QUERIES];
    char who[96] = "";
    if (artist && *artist && strcasecmp(artist, "<unknown>")) {
        tidy(artist, who, sizeof(who), true);
        size_t n = strlen(who);
        if (n > 8 && !strcasecmp(who + n - 8, " - Topic")) who[n - 8] = 0;
        if (is_label(who)) *who = 0;
    }
    const char *sources[2] = { title, filename };
    for (int s = 0; s < 2; s++) {
        if (!sources[s] || !*sources[s]) continue;
        char name[192];
        clean_name(sources[s], name, sizeof(name));
        for (int everything = 0; everything < 2; everything++) {
            Seg raw[MAX_SEGS];
            int total = split_segments(name, raw);
            char good[MAX_SEGS][128], bad[MAX_SEGS][128];
            int ngood = 0, nbad = 0;
            for (int i = 0; i < total; i++) {
                char part[128], strict[128];
                tidy(raw[i].text, part, sizeof(part), everything);
                char norm[8];
                text_normalize(part, norm, sizeof(norm));
                if (!*norm) continue;
                /* Los números de pista (05) no son ni título ni artista. */
                bool digits = true;
                for (const char *q = norm; *q; q++)
                    if ((*q < '0' || *q > '9') && *q != ' ') digits = false;
                if (digits && strlen(norm) < 7) continue;
                tidy(raw[i].text, strict, sizeof(strict), true);
                bool label = is_label(strict);
                bool dup = false;
                for (int k = 0; k < ngood; k++) dup |= !strcmp(good[k], part);
                for (int k = 0; k < nbad; k++) dup |= !strcmp(bad[k], part);
                if (dup) continue;
                snprintf(label ? bad[nbad++] : good[ngood++], 128, "%s", label ? strict : part);
            }
            if (!ngood) { /* todo parecía sello: mejor probar que nada */
                for (int k = 0; k < nbad; k++) snprintf(good[ngood++], 128, "%s", bad[k]);
                nbad = 0;
            }
            if (ngood == 1) {
                char *by = NULL;
                for (char *p = good[0]; *p; p++)
                    if (!strncasecmp(p, " by ", 4)) by = p;
                if (by) {
                    char t[128];
                    snprintf(t, sizeof(t), "%.*s", (int)(by - good[0]), good[0]);
                    add(out, &count, t, by + 4);
                }
                add(out, &count, good[0], who);
                add(out, &count, good[0], "");
                /* "Artista: Título" (como los nombra LRCLIB): también se prueba partido. */
                char *colon = strstr(good[0], ": ");
                if (colon && colon != good[0] && colon[2]) {
                    char left[128];
                    snprintf(left, sizeof(left), "%.*s", (int)(colon - good[0]), good[0]);
                    add(out, &count, colon + 2, left);
                    add(out, &count, left, colon + 2);
                }
            } else if (ngood > 1) {
                /* Con muchos trozos (Artista - Álbum - Pista - Título): los dos primeros y el último. */
                if (ngood > 3) {
                    snprintf(good[2], 128, "%s", good[ngood - 1]);
                    ngood = 3;
                }
                int n = ngood < 3 ? ngood : 3;
                for (int i = 0; i < n; i++)
                    for (int j = i + 1; j < n; j++) {
                        add(out, &count, good[j], good[i]); /* "Artista - Título" */
                        add(out, &count, good[i], good[j]); /* "Título - Artista" */
                    }
                if (*who)
                    for (int i = 0; i < n; i++) add(out, &count, good[i], who);
                /* El título solo: lo que sobra puede ser basura ("Full layout"). */
                for (int i = 0; i < n; i++) add_to(late, MAX_QUERIES, &nlate, good[i], "");
            }
            for (int k = 0; k < nbad; k++) add_to(late, MAX_QUERIES, &nlate, bad[k], "");
        }
    }
    for (int i = 0; i < nlate && count < MAX_QUERIES; i++) {
        bool seen = false;
        for (int k = 0; k < count; k++)
            seen |= !strcmp(out[k].title, late[i].title) && !strcmp(out[k].artist, late[i].artist);
        if (!seen) out[count++] = late[i];
    }
    add_official(out, &count);
    return count;
}

float text_score(const Query *q, const char *title, const char *artist, double ours, double theirs)
{
    float t = text_similarity(q->title, title);
    char clean[160];
    tidy(title, clean, sizeof(clean), true);
    float t2 = text_similarity(q->title, clean) * 0.99f;
    if (t2 > t) t = t2;
    /* "Zero To Hero - From A Minecraft Movie Soundtrack": cualquier trozo puede ser el título. */
    Seg parts[MAX_SEGS];
    int np = split_segments(title, parts);
    for (int i = 0; np > 1 && i < np; i++) {
        tidy(parts[i].text, clean, sizeof(clean), true);
        if (is_label(clean)) continue;
        float t3 = text_similarity(q->title, clean) * 0.99f;
        if (t3 > t) t = t3;
    }
    if (t < 0.55f) return 0;
    float bonus = 0.05f;
    if (ours > 0 && theirs > 0) {
        double d = ours - theirs;
        bonus = fabs(d) <= 3 ? 0.14f : fabs(d) <= 10 ? 0.09f : d < 0 ? 0.04f : 0.02f;
    }
    if (!*q->artist) {
        /* Un título corto y sin artista lo comparten muchas canciones: la duración decide. */
        char n[160];
        text_normalize(q->title, n, sizeof(n));
        int words = 1;
        for (char *p = n; *p; p++) words += *p == ' ';
        bool longer = ours > 0 && theirs > 0 && ours - theirs > 10;
        return words <= 2 && longer ? (t * 0.74f + bonus) * 0.8f : t * 0.74f + bonus;
    }
    float a = text_similarity(q->artist, artist);
    /* "Bizarrap, Quevedo": vale con que coincida uno. */
    char names[192];
    snprintf(names, sizeof(names), "%s", artist);
    for (char *save = NULL, *one = strtok_r(names, ",&;/", &save); one; one = strtok_r(NULL, ",&;/", &save)) {
        float each = text_similarity(q->artist, one);
        if (each > a) a = each;
    }
    return a >= 0.6f ? t * 0.6f + a * 0.26f + bonus : t * 0.6f + bonus - 0.02f;
}

/* ---- versiones ---- */

static void parts(const char *v, unsigned long p[4])
{
    if (*v == 'v' || *v == 'V') v++;
    p[0] = p[1] = p[2] = 0;
    p[3] = ~0ul;
    sscanf(v, "%lu.%lu.%lu", &p[0], &p[1], &p[2]);
    const char *dev = strstr(v, "-dev.");
    if (dev) p[3] = strtoul(dev + 5, NULL, 10);
}

bool version_newer(const char *candidate, const char *current)
{
    unsigned long a[4], b[4];
    parts(candidate, a);
    parts(current, b);
    for (int i = 0; i < 4; i++)
        if (a[i] != b[i]) return a[i] > b[i];
    return false;
}
