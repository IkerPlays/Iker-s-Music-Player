#include "library.h"
#include <dirent.h>
#include <strings.h>
#include <sys/stat.h>

#define MAX_SONGS 4000
#define MAX_DEPTH 6

Config g_config = { .music = "sdmc:/Music", .autoLyrics = true, .repeat = 1 };
Song *g_songs;
int g_songCount;

static int capacity;

uint32_t path_hash(const char *path)
{
    uint32_t h = 2166136261u;
    for (; *path; path++) h = (h ^ (uint8_t)*path) * 16777619u;
    return h;
}

void config_load(void)
{
    FILE *f = fopen(DATA_DIR "/config.txt", "r");
    if (!f) return;
    char line[PATH_LEN + 32];
    while (fgets(line, sizeof(line), f)) {
        line[strcspn(line, "\r\n")] = 0;
        char *value = strchr(line, '=');
        if (!value) continue;
        *value++ = 0;
        if (!strcmp(line, "music") && *value) snprintf(g_config.music, sizeof(g_config.music), "%s", value);
        else if (!strcmp(line, "devbuilds")) g_config.devbuilds = atoi(value) != 0;
        else if (!strcmp(line, "lyrics")) g_config.autoLyrics = atoi(value) != 0;
        else if (!strcmp(line, "shuffle")) g_config.shuffle = atoi(value) != 0;
        else if (!strcmp(line, "repeat")) g_config.repeat = atoi(value) % 3;
        else if (!strcmp(line, "eq")) g_config.eq = atoi(value);
    }
    fclose(f);
}

void config_save(void)
{
    FILE *f = fopen(DATA_DIR "/config.txt", "w");
    if (!f) return;
    fprintf(f, "music=%s\ndevbuilds=%d\nlyrics=%d\nshuffle=%d\nrepeat=%d\neq=%d\n", g_config.music,
            g_config.devbuilds, g_config.autoLyrics, g_config.shuffle, g_config.repeat, g_config.eq);
    fclose(f);
}

static bool audio_file(const char *name)
{
    static const char *const EXT[] = { ".mp3", ".ogg", ".opus", ".flac", ".wav", NULL };
    const char *dot = strrchr(name, '.');
    for (int i = 0; dot && EXT[i]; i++)
        if (!strcasecmp(dot, EXT[i])) return true;
    return false;
}

static void add_song(const char *path, const char *name)
{
    if (g_songCount == capacity) {
        int next = capacity ? capacity * 2 : 128;
        Song *grown = realloc(g_songs, (size_t)next * sizeof(Song));
        if (!grown) return;
        g_songs = grown;
        capacity = next;
    }
    Song *s = &g_songs[g_songCount];
    memset(s, 0, sizeof(*s));
    s->path = strdup(path);
    if (!s->path) return;
    snprintf(s->title, sizeof(s->title), "%s", name);
    char *dot = strrchr(s->title, '.');
    if (dot) *dot = 0;
    g_songCount++;
}

static void scan(const char *dir, int depth)
{
    DIR *d = opendir(dir);
    if (!d) return;
    struct dirent *e;
    while (g_songCount < MAX_SONGS && (e = readdir(d))) {
        if (e->d_name[0] == '.') continue;
        char path[PATH_LEN];
        if (snprintf(path, sizeof(path), "%s/%s", dir, e->d_name) >= (int)sizeof(path)) continue;
        if (e->d_type == DT_DIR) {
            if (depth < MAX_DEPTH) scan(path, depth + 1);
        } else if (audio_file(e->d_name)) {
            add_song(path, e->d_name);
        }
    }
    closedir(d);
}

static int by_name(const void *a, const void *b)
{
    return strcasecmp(((const Song *)a)->path, ((const Song *)b)->path);
}

static void favorites_load(void)
{
    FILE *f = fopen(DATA_DIR "/favorites.txt", "r");
    if (!f) return;
    char line[PATH_LEN];
    while (fgets(line, sizeof(line), f)) {
        line[strcspn(line, "\r\n")] = 0;
        for (int i = 0; i < g_songCount; i++)
            if (!strcmp(g_songs[i].path, line)) g_songs[i].favorite = true;
    }
    fclose(f);
}

void favorites_save(void)
{
    FILE *f = fopen(DATA_DIR "/favorites.txt", "w");
    if (!f) return;
    for (int i = 0; i < g_songCount; i++)
        if (g_songs[i].favorite) fprintf(f, "%s\n", g_songs[i].path);
    fclose(f);
}

void library_free(void)
{
    for (int i = 0; i < g_songCount; i++) free(g_songs[i].path);
    free(g_songs);
    g_songs = NULL;
    g_songCount = capacity = 0;
}

void library_scan(void)
{
    library_free();
    scan(g_config.music, 0);
    if (g_songCount) qsort(g_songs, (size_t)g_songCount, sizeof(Song), by_name);
    favorites_load();
}

int offset_load(const char *path)
{
    char file[PATH_LEN];
    snprintf(file, sizeof(file), LYRICS_DIR "/%08lx.off", (unsigned long)path_hash(path));
    FILE *f = fopen(file, "r");
    int ms = 0;
    if (f) {
        if (fscanf(f, "%d", &ms) != 1) ms = 0;
        fclose(f);
    }
    return ms;
}

void offset_save(const char *path, int ms)
{
    char file[PATH_LEN];
    snprintf(file, sizeof(file), LYRICS_DIR "/%08lx.off", (unsigned long)path_hash(path));
    FILE *f = fopen(file, "w");
    if (!f) return;
    fprintf(f, "%d\n", ms);
    fclose(f);
}

/* ---- ID3v2 ---- */

static uint32_t be32(const uint8_t *p) { return (uint32_t)p[0] << 24 | p[1] << 16 | p[2] << 8 | p[3]; }
static uint32_t syncsafe(const uint8_t *p)
{
    return (uint32_t)(p[0] & 127) << 21 | (p[1] & 127) << 14 | (p[2] & 127) << 7 | (p[3] & 127);
}

static size_t put_utf8(char *out, size_t size, size_t n, uint32_t c)
{
    if (c < 0x80 && n + 1 < size) out[n++] = (char)c;
    else if (c < 0x800 && n + 2 < size) {
        out[n++] = (char)(0xC0 | c >> 6);
        out[n++] = (char)(0x80 | (c & 63));
    } else if (c >= 0x800 && c < 0x10000 && n + 3 < size) {
        out[n++] = (char)(0xE0 | c >> 12);
        out[n++] = (char)(0x80 | (c >> 6 & 63));
        out[n++] = (char)(0x80 | (c & 63));
    }
    return n;
}

static void id3_text(const uint8_t *data, size_t length, char *out, size_t size)
{
    if (length < 2) return;
    int encoding = *data++;
    length--;
    size_t n = 0;
    if (encoding == 0) {
        for (size_t i = 0; i < length && data[i]; i++) n = put_utf8(out, size, n, data[i]);
    } else if (encoding == 3) {
        while (n < length && n + 1 < size && data[n]) out[n] = (char)data[n], n++;
    } else {
        bool big = encoding == 2;
        if (length >= 2 && data[0] == 0xFE && data[1] == 0xFF) big = true, data += 2, length -= 2;
        else if (length >= 2 && data[0] == 0xFF && data[1] == 0xFE) big = false, data += 2, length -= 2;
        for (size_t i = 0; i + 1 < length; i += 2) {
            uint32_t c = big ? data[i] << 8 | data[i + 1] : data[i + 1] << 8 | data[i];
            if (!c) break;
            n = put_utf8(out, size, n, c);
        }
    }
    if (n) out[n] = 0;
}

/* `id` (4 letras exactas) es una de las palabras de `wanted`. */
static bool wants(const char *wanted, const char id[5])
{
    if (strlen(id) != 4) return false;
    for (const char *p = wanted; (p = strstr(p, id)) != NULL; p += 1)
        if ((p == wanted || p[-1] == ' ') && (p[4] == ' ' || p[4] == 0)) return true;
    return false;
}

typedef void (*FrameFn)(const char *id, const uint8_t *data, size_t length, void *user);

/* Recorre los marcos ID3v2.3/2.4 sin cargar la etiqueta entera. */
static void id3_frames(const char *path, const char *wanted, size_t maxFrame, FrameFn fn, void *user)
{
    FILE *f = fopen(path, "rb");
    if (!f) return;
    uint8_t head[10];
    if (fread(head, 1, 10, f) != 10 || memcmp(head, "ID3", 3) || head[3] < 3 || head[3] > 4) {
        fclose(f);
        return;
    }
    long end = 10 + (long)syncsafe(head + 6);
    while (ftell(f) + 10 <= end) {
        uint8_t frame[10];
        if (fread(frame, 1, 10, f) != 10 || !frame[0]) break;
        uint32_t length = head[3] == 4 ? syncsafe(frame + 4) : be32(frame + 4);
        if (!length || (long)length > end - ftell(f)) break;
        char id[5] = { frame[0], frame[1], frame[2], frame[3], 0 };
        if (wants(wanted, id) && length <= maxFrame) {
            uint8_t *data = malloc(length);
            if (!data) break;
            if (fread(data, 1, length, f) == length) fn(id, data, length, user);
            free(data);
        } else if (fseek(f, (long)length, SEEK_CUR)) {
            break;
        }
    }
    fclose(f);
}

static void on_text(const char *id, const uint8_t *data, size_t length, void *user)
{
    Song *s = user;
    if (!strcmp(id, "TIT2")) id3_text(data, length, s->title, sizeof(s->title));
    else id3_text(data, length, s->artist, sizeof(s->artist));
}

void library_tags(int index)
{
    if (index < 0 || index >= g_songCount || g_songs[index].tagged) return;
    g_songs[index].tagged = true;
    id3_frames(g_songs[index].path, "TIT2 TPE1", 2048, on_text, &g_songs[index]);
}

typedef struct { uint8_t *data; size_t size; } Picture;

static void on_picture(const char *id, const uint8_t *data, size_t length, void *user)
{
    (void)id;
    Picture *p = user;
    if (p->data || length < 8) return;
    int encoding = data[0];
    size_t at = 1;
    while (at < length && data[at]) at++; /* tipo MIME */
    at += 2;                              /* \0 y tipo de imagen */
    if (encoding == 1 || encoding == 2) {
        while (at + 1 < length && (data[at] || data[at + 1])) at += 2;
        at += 2;
    } else {
        while (at < length && data[at]) at++;
        at++;
    }
    if (at >= length) return;
    p->data = malloc(length - at);
    if (!p->data) return;
    memcpy(p->data, data + at, length - at);
    p->size = length - at;
}

static uint8_t *read_file(const char *path, size_t max, size_t *size)
{
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long length = ftell(f);
    rewind(f);
    uint8_t *data = length > 0 && (size_t)length <= max ? malloc((size_t)length) : NULL;
    if (data && fread(data, 1, (size_t)length, f) != (size_t)length) {
        free(data);
        data = NULL;
    }
    fclose(f);
    if (data) *size = (size_t)length;
    return data;
}

uint8_t *cover_load(const char *path, size_t *size)
{
    Picture p = { 0 };
    id3_frames(path, "APIC", 1536 * 1024, on_picture, &p);
    if (p.data) {
        *size = p.size;
        return p.data;
    }
    static const char *const NAMES[] = { "cover.jpg", "folder.jpg", "cover.png", "folder.png" };
    const char *slash = strrchr(path, '/');
    if (!slash) return NULL;
    for (int i = 0; i < 4; i++) {
        char file[PATH_LEN];
        snprintf(file, sizeof(file), "%.*s/%s", (int)(slash - path), path, NAMES[i]);
        uint8_t *data = read_file(file, 1536 * 1024, size);
        if (data) return data;
    }
    return NULL;
}

int library_add(const char *path)
{
    for (int i = 0; i < g_songCount; i++)
        if (!strcmp(g_songs[i].path, path)) return i;
    if (g_songCount >= MAX_SONGS) return -1;
    const char *name = strrchr(path, '/');
    int before = g_songCount;
    add_song(path, name ? name + 1 : path);
    if (g_songCount == before) return -1;
    return before;
}

int library_find(const char *path)
{
    for (int i = 0; i < g_songCount; i++)
        if (!strcmp(g_songs[i].path, path)) return i;
    return -1;
}
