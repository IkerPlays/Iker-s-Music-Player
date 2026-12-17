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
    while (s < end && isdigit((unsigned char)*s)) min = min * 10 + (*s++ - '0'), digits++;
    if (!digits || s >= end || *s++ != ':') return false;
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
    return x->ms - y->ms;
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
                offset = atoi(p + 8);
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

float text_similarity(const char *a, const char *b)
{
    char x[160], y[160];
    text_normalize(a, x, sizeof(x));
    text_normalize(b, y, sizeof(y));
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
    return best;
}

static const char *const NOISE[] = {
    "official", "oficial", "video", "audio", "lyric", "lyrics", "letra", "visualizer", "hd", "4k",
    "remaster", "remastered", "feat", "ft", "kbps", "sped", "slowed", "reverb", "nightcore", "8d",
    "edit", "acortada", "recortada", "cortada", "version", "full", "short", "con", "prod", NULL };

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
        "slowed", "nightcore", "acortada", "recortada", "cortada", "official", "audio", NULL };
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

static void clean_name(const char *in, char *out, size_t size)
{
    snprintf(out, size, "%s", in);
    char *dot = strrchr(out, '.');
    if (dot && strlen(dot) <= 5 && !strchr(dot, ' ')) *dot = 0;
    for (char *p = out; *p; p++)
        if (*p == '_') *p = ' ';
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

static void add(Query out[MAX_QUERIES], int *count, const char *title, const char *artist)
{
    char t[128], k[128];
    text_normalize(title, t, sizeof(t));
    if (strlen(t) < 2 || *count >= MAX_QUERIES) return;
    for (int i = 0; i < *count; i++) {
        text_normalize(out[i].title, k, sizeof(k));
        if (!strcmp(k, t) && !strcasecmp(out[i].artist, artist)) return;
    }
    snprintf(out[*count].title, sizeof(out->title), "%s", title);
    snprintf(out[*count].artist, sizeof(out->artist), "%s", artist);
    (*count)++;
}

int text_queries(const char *title, const char *artist, const char *filename, Query out[MAX_QUERIES])
{
    int count = 0;
    char who[96] = "";
    if (artist && *artist && strcasecmp(artist, "<unknown>")) tidy(artist, who, sizeof(who), true);
    const char *sources[2] = { title, filename };
    for (int s = 0; s < 2; s++) {
        if (!sources[s] || !*sources[s]) continue;
        char name[192];
        clean_name(sources[s], name, sizeof(name));
        for (int everything = 0; everything < 2; everything++) {
            char clean[192];
            tidy(name, clean, sizeof(clean), everything);
            char *dash = strstr(clean, " - ");
            if (dash) {
                *dash = 0;
                char a[128], b[128];
                tidy(clean, a, sizeof(a), everything);
                tidy(dash + 3, b, sizeof(b), everything);
                add(out, &count, b, a);
                add(out, &count, a, b);
                if (*who) add(out, &count, b, who);
            } else {
                add(out, &count, clean, who);
                add(out, &count, clean, "");
            }
        }
    }
    return count;
}

float text_score(const Query *q, const char *title, const char *artist, double ours, double theirs)
{
    float t = text_similarity(q->title, title);
    char clean[160];
    tidy(title, clean, sizeof(clean), true);
    float t2 = text_similarity(q->title, clean) * 0.99f;
    if (t2 > t) t = t2;
    if (t < 0.55f) return 0;
    float bonus = 0.05f;
    if (ours > 0 && theirs > 0) {
        double d = ours - theirs;
        bonus = fabs(d) <= 3 ? 0.14f : fabs(d) <= 10 ? 0.09f : d < 0 ? 0.04f : 0.02f;
    }
    if (!*q->artist) return t * 0.74f + bonus;
    float a = text_similarity(q->artist, artist);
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
