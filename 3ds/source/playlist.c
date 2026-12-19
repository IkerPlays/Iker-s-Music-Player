#include "playlist.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

Playlist g_playlists[PL_MAX];
int g_playlistCount;

static void free_one(Playlist *p)
{
    for (int i = 0; i < p->count; i++) free(p->paths[i]);
    free(p->paths);
    memset(p, 0, sizeof(*p));
}

void pl_clear(void)
{
    for (int i = 0; i < g_playlistCount; i++) free_one(&g_playlists[i]);
    g_playlistCount = 0;
}

static void clean_name(const char *in, char *out)
{
    size_t n = 0;
    while (*in == ' ') in++;
    for (; *in && n + 1 < PL_NAME; in++)
        if ((unsigned char)*in >= 32 && *in != '[' && *in != ']') out[n++] = *in;
    while (n && out[n - 1] == ' ') n--;
    out[n] = 0;
}

int pl_find(const char *name)
{
    char clean[PL_NAME];
    clean_name(name, clean);
    for (int i = 0; i < g_playlistCount; i++)
        if (!strcasecmp(g_playlists[i].name, clean)) return i;
    return -1;
}

int pl_create(const char *name)
{
    char clean[PL_NAME];
    clean_name(name, clean);
    if (!*clean || g_playlistCount >= PL_MAX || pl_find(clean) >= 0) return -1;
    Playlist *p = &g_playlists[g_playlistCount];
    memset(p, 0, sizeof(*p));
    snprintf(p->name, sizeof(p->name), "%s", clean);
    return g_playlistCount++;
}

bool pl_has(int pl, const char *path)
{
    if (pl < 0 || pl >= g_playlistCount) return false;
    for (int i = 0; i < g_playlists[pl].count; i++)
        if (!strcmp(g_playlists[pl].paths[i], path)) return true;
    return false;
}

bool pl_add(int pl, const char *path)
{
    if (pl < 0 || pl >= g_playlistCount || !path || !*path || strpbrk(path, "\r\n")) return false;
    Playlist *p = &g_playlists[pl];
    if (p->count >= PL_MAX_SONGS || pl_has(pl, path)) return false;
    char **grown = realloc(p->paths, (size_t)(p->count + 1) * sizeof(char *));
    if (!grown) return false;
    p->paths = grown;
    char *copy = strdup(path);
    if (!copy) return false;
    p->paths[p->count++] = copy;
    return true;
}

void pl_remove_song(int pl, int position)
{
    if (pl < 0 || pl >= g_playlistCount) return;
    Playlist *p = &g_playlists[pl];
    if (position < 0 || position >= p->count) return;
    free(p->paths[position]);
    memmove(&p->paths[position], &p->paths[position + 1], (size_t)(p->count - position - 1) * sizeof(char *));
    p->count--;
}

void pl_delete(int pl)
{
    if (pl < 0 || pl >= g_playlistCount) return;
    free_one(&g_playlists[pl]);
    memmove(&g_playlists[pl], &g_playlists[pl + 1], (size_t)(g_playlistCount - pl - 1) * sizeof(Playlist));
    memset(&g_playlists[g_playlistCount - 1], 0, sizeof(Playlist));
    g_playlistCount--;
}

char *pl_format(void)
{
    size_t need = 1;
    for (int i = 0; i < g_playlistCount; i++) {
        need += strlen(g_playlists[i].name) + 4;
        for (int j = 0; j < g_playlists[i].count; j++) need += strlen(g_playlists[i].paths[j]) + 1;
    }
    char *out = malloc(need), *w = out;
    if (!out) return NULL;
    for (int i = 0; i < g_playlistCount; i++) {
        w += sprintf(w, "[%s]\n", g_playlists[i].name);
        for (int j = 0; j < g_playlists[i].count; j++) w += sprintf(w, "%s\n", g_playlists[i].paths[j]);
    }
    *w = 0;
    return out;
}

void pl_parse(const char *text)
{
    pl_clear();
    int cur = -1;
    const char *p = text ? text : "";
    while (*p) {
        size_t len = strcspn(p, "\n");
        char line[600];
        size_t n = len < sizeof(line) - 1 ? len : sizeof(line) - 1;
        memcpy(line, p, n);
        while (n && line[n - 1] == '\r') n--;
        line[n] = 0;
        p += len + (p[len] == '\n');
        if (!*line) continue;
        if (line[0] == '[' && line[n - 1] == ']') {
            line[n - 1] = 0;
            int found = pl_find(line + 1);
            cur = found >= 0 ? found : pl_create(line + 1);
        } else if (cur >= 0) {
            pl_add(cur, line);
        }
    }
}

bool pl_load(const char *file)
{
    FILE *f = fopen(file, "rb");
    if (!f) return false;
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    rewind(f);
    if (size < 0 || size > 4 * 1024 * 1024) {
        fclose(f);
        return false;
    }
    char *text = malloc((size_t)size + 1);
    if (!text) {
        fclose(f);
        return false;
    }
    size_t got = fread(text, 1, (size_t)size, f);
    text[got] = 0;
    fclose(f);
    pl_parse(text);
    free(text);
    return true;
}

bool pl_save(const char *file)
{
    char *text = pl_format();
    if (!text) return false;
    char tmp[600];
    snprintf(tmp, sizeof(tmp), "%s.tmp", file);
    FILE *f = fopen(tmp, "wb");
    bool ok = f && fwrite(text, 1, strlen(text), f) == strlen(text);
    if (f && fclose(f)) ok = false;
    free(text);
    if (ok) {
        remove(file); /* en FAT rename no sobrescribe */
        ok = rename(tmp, file) == 0;
    } else if (f) {
        remove(tmp);
    }
    return ok;
}
