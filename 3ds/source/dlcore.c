#include "dlcore.h"
#include <cJSON.h>
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void copy(char *out, size_t size, const char *in)
{
    if (!size) return;
    snprintf(out, size, "%s", in ? in : "");
}

static const char *str(const cJSON *obj, const char *key)
{
    const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);
    return cJSON_IsString(v) && v->valuestring ? v->valuestring : "";
}

static bool track_id(const char *id)
{
    if (strlen(id) != 22) return false;
    for (int i = 0; i < 22; i++)
        if (!isalnum((unsigned char)id[i])) return false;
    return true;
}

int dl_parse_search(const char *json, DlTrack *out, int max)
{
    cJSON *root = cJSON_Parse(json ? json : "");
    int n = 0;
    const cJSON *list = root ? cJSON_GetObjectItemCaseSensitive(root, "results") : NULL;
    const cJSON *it;
    cJSON_ArrayForEach(it, list)
    {
        if (n >= max) break;
        const char *id = str(it, "id");
        if (!track_id(id) || !*str(it, "title")) continue;
        DlTrack *t = &out[n++];
        memset(t, 0, sizeof(*t));
        copy(t->id, sizeof(t->id), id);
        copy(t->title, sizeof(t->title), str(it, "title"));
        copy(t->artist, sizeof(t->artist), str(it, "artist"));
        copy(t->album, sizeof(t->album), str(it, "album"));
        const cJSON *ms = cJSON_GetObjectItemCaseSensitive(it, "duration_ms");
        t->seconds = cJSON_IsNumber(ms) && ms->valuedouble > 0 && ms->valuedouble < 86400000.0 ? (int)(ms->valuedouble / 1000) : 0;
        snprintf(t->url, sizeof(t->url), "https://open.spotify.com/track/%s", id);
    }
    cJSON_Delete(root);
    return n;
}

static int number(const cJSON *obj, const char *key)
{
    const cJSON *v = cJSON_GetObjectItemCaseSensitive(obj, key);
    return cJSON_IsNumber(v) && v->valuedouble >= 0 && v->valuedouble < 1e9 ? (int)v->valuedouble : 0;
}

bool dl_parse_job(const char *json, DlJob *out)
{
    memset(out, 0, sizeof(*out));
    cJSON *root = cJSON_Parse(json ? json : "");
    if (!root) return false;
    const char *id = str(root, "id");
    bool ok = strlen(id) == 16;
    for (int i = 0; ok && i < 16; i++) ok = isxdigit((unsigned char)id[i]) != 0;
    if (ok) {
        copy(out->id, sizeof(out->id), id);
        const char *s = str(root, "status");
        out->status = !strcmp(s, "QUEUED") ? DLJ_QUEUED : !strcmp(s, "PROCESSING") ? DLJ_PROCESSING : !strcmp(s, "COMPLETED") ? DLJ_COMPLETED
                    : !strcmp(s, "FAILED") ? DLJ_FAILED : !strcmp(s, "CANCELLED") ? DLJ_CANCELLED : DLJ_NONE;
        out->progress = number(root, "progress");
        out->total = number(root, "total");
        out->processed = number(root, "processed");
        copy(out->name, sizeof(out->name), str(root, "name"));
        copy(out->error, sizeof(out->error), str(root, "error"));
        const cJSON *files = cJSON_GetObjectItemCaseSensitive(root, "files");
        out->fileCount = cJSON_IsArray(files) ? cJSON_GetArraySize(files) : 0;
    }
    cJSON_Delete(root);
    return ok && out->status != DLJ_NONE;
}

bool dl_job_file(const char *json, int index, char *name, size_t size, long *bytes)
{
    cJSON *root = cJSON_Parse(json ? json : "");
    if (!root) return false;
    const cJSON *f = cJSON_GetArrayItem(cJSON_GetObjectItemCaseSensitive(root, "files"), index);
    bool ok = false;
    if (f) {
        const char *rel = *str(f, "rel") ? str(f, "rel") : str(f, "name");
        ok = dl_safe_rel(rel, name, size);
        if (bytes) *bytes = (long)number(f, "size");
    }
    cJSON_Delete(root);
    return ok;
}

bool dl_base_url(const char *in, char *out, size_t size)
{
    char tmp[200];
    while (in && isspace((unsigned char)*in)) in++;
    if (!in || strncmp(in, "https://", 8) || strlen(in) >= sizeof(tmp)) return false;
    copy(tmp, sizeof(tmp), in);
    size_t n = strlen(tmp);
    while (n && (isspace((unsigned char)tmp[n - 1]) || tmp[n - 1] == '/')) tmp[--n] = 0;
    const char *host = tmp + 8;
    if (!*host) return false;
    for (const char *p = host; *p; p++)
        if (!isalnum((unsigned char)*p) && *p != '.' && *p != '-' && *p != ':') return false;
    if (strlen(tmp) + 1 > size) return false;
    copy(out, size, tmp);
    return true;
}

void dl_safe_name(const char *in, char *out, size_t size)
{
    size_t n = 0;
    for (const unsigned char *p = (const unsigned char *)in; *p && n + 1 < size && n < 100; p++)
        out[n++] = (*p < 32 || strchr("<>:\"/\\|?*", *p)) ? '_' : (char)*p;
    out[n] = 0;
    while (n && (out[n - 1] == ' ' || out[n - 1] == '.')) out[--n] = 0;
    size_t lead = 0;
    while (out[lead] == ' ' || out[lead] == '.') lead++;
    if (lead) memmove(out, out + lead, strlen(out + lead) + 1);
    if (!*out) copy(out, size, "Descarga");
}

bool dl_safe_rel(const char *in, char *out, size_t size)
{
    if (!in || !*in || strlen(in) >= 400 || strchr(in, ':') || in[0] == '/' || in[0] == '\\') return false;
    char tmp[400];
    size_t n = 0;
    for (const char *p = in; *p; p++) tmp[n++] = *p == '\\' ? '/' : *p;
    tmp[n] = 0;
    out[0] = 0;
    size_t used = 0;
    char *save = NULL;
    for (char *part = strtok_r(tmp, "/", &save); part; part = strtok_r(NULL, "/", &save)) {
        if (!strcmp(part, ".") || !strcmp(part, "..")) return false;
        char safe[110];
        dl_safe_name(part, safe, sizeof(safe));
        /* dl_safe_name recorta a 100: conserva la extensión del último trozo */
        int w = snprintf(out + used, size - used, "%s%s", used ? "/" : "", safe);
        if (w < 0 || (size_t)w >= size - used) return false;
        used += (size_t)w;
    }
    return used > 0;
}

bool dl_is_offline(long status, const char *body)
{
    if (status != 503 || !body) return false;
    cJSON *root = cJSON_Parse(body);
    bool off = root && !strcmp(str(root, "status"), "offline");
    cJSON_Delete(root);
    return off;
}

static bool valid_id(const char *id, size_t lo, size_t hi)
{
    size_t n = strlen(id);
    if (n < lo || n > hi) return false;
    for (size_t i = 0; i < n; i++)
        if (!isalnum((unsigned char)id[i]) && id[i] != '_' && id[i] != '-') return false;
    return true;
}

static const char *param(const char *query, const char *key, char *buf, size_t size)
{
    size_t k = strlen(key);
    for (const char *p = query; p && *p;) {
        if (!strncmp(p, key, k) && p[k] == '=') {
            size_t n = strcspn(p + k + 1, "&#");
            if (n >= size) return NULL;
            memcpy(buf, p + k + 1, n);
            buf[n] = 0;
            return buf;
        }
        p = strchr(p, '&');
        if (p) p++;
    }
    return NULL;
}

bool dl_detect_link(const char *in, char *out, size_t size, bool *spotify)
{
    char t[400];
    while (in && isspace((unsigned char)*in)) in++;
    if (!in || !*in || strlen(in) >= sizeof(t)) return false;
    copy(t, sizeof(t), in);
    size_t n = strlen(t);
    while (n && isspace((unsigned char)t[n - 1])) t[--n] = 0;
    for (size_t i = 0; i < n; i++)
        if ((unsigned char)t[i] < 33) return false;

    char kind[16], id[80], buf[100];
    if (!strncmp(t, "spotify:", 8)) {
        if (sscanf(t + 8, "%15[a-z]:%79s", kind, id) != 2 || strchr(id, ':')) return false;
        if (strcmp(kind, "playlist") && strcmp(kind, "album") && strcmp(kind, "track")) return false;
        if (strlen(id) != 22 || !valid_id(id, 22, 22)) return false;
        snprintf(out, size, "https://open.spotify.com/%s/%s", kind, id);
        if (spotify) *spotify = true;
        return true;
    }
    const char *rest = !strncmp(t, "https://", 8) ? t + 8 : !strncmp(t, "http://", 7) ? t + 7 : NULL;
    if (!rest) return false;
    char host[64];
    size_t hl = strcspn(rest, "/?#");
    if (hl == 0 || hl >= sizeof(host)) return false;
    for (size_t i = 0; i < hl; i++) host[i] = (char)tolower((unsigned char)rest[i]);
    host[hl] = 0;
    const char *path = rest + hl;
    if (*path == '/') path++;
    char pathbuf[300];
    size_t pl = strcspn(path, "?#");
    if (pl >= sizeof(pathbuf)) return false;
    memcpy(pathbuf, path, pl);
    pathbuf[pl] = 0;
    while (pl && pathbuf[pl - 1] == '/') pathbuf[--pl] = 0;
    const char *q = strchr(path, '?');
    q = q ? q + 1 : "";

    if (!strcmp(host, "open.spotify.com")) {
        char *p = pathbuf;
        if (!strncmp(p, "intl-", 5)) {
            char *slash = strchr(p, '/');
            if (!slash) return false;
            p = slash + 1;
        }
        if (sscanf(p, "%15[a-z]/%79s", kind, id) != 2 || strchr(id, '/')) return false;
        if (strcmp(kind, "playlist") && strcmp(kind, "album") && strcmp(kind, "track")) return false;
        if (!valid_id(id, 22, 22)) return false;
        snprintf(out, size, "https://open.spotify.com/%s/%s", kind, id);
        if (spotify) *spotify = true;
        return true;
    }
    if (!strcmp(host, "youtu.be")) {  /* enlace corto: youtu.be/ID, a veces con ?list=... */
        if (strlen(pathbuf) < 11 || (pathbuf[11] && pathbuf[11] != '/')) return false;
        char vid[12];
        memcpy(vid, pathbuf, 11);
        vid[11] = 0;
        if (!valid_id(vid, 11, 11)) return false;
        const char *list = param(q, "list", buf, sizeof(buf));
        if (list && valid_id(list, 10, 64) && strncmp(list, "RD", 2))
            snprintf(out, size, "https://music.youtube.com/playlist?list=%s", list);
        else
            snprintf(out, size, "https://music.youtube.com/watch?v=%s", vid);
        if (spotify) *spotify = false;
        return true;
    }
    if (!strcmp(host, "music.youtube.com") || !strcmp(host, "www.youtube.com") || !strcmp(host, "youtube.com") || !strcmp(host, "m.youtube.com")) {
        const char *list = param(q, "list", buf, sizeof(buf));
        if ((!strcmp(pathbuf, "playlist") || !strcmp(pathbuf, "watch")) && list && valid_id(list, 10, 64) && strncmp(list, "RD", 2)) {
            snprintf(out, size, "https://music.youtube.com/playlist?list=%s", list);
            if (spotify) *spotify = false;
            return true;
        }
        const char *v = param(q, "v", buf, sizeof(buf));
        if (!strcmp(pathbuf, "watch") && v && valid_id(v, 11, 11)) {
            snprintf(out, size, "https://music.youtube.com/watch?v=%s", v);
            if (spotify) *spotify = false;
            return true;
        }
    }
    return false;
}

const char *dl_http_message(long status)
{
    switch (status) {
    case 0: return "Sin conexión con Netlify";
    case 401: return "La API key no es válida";
    case 400: return "Dirección o texto no válido";
    case 429: return "El servidor está ocupado, prueba en un momento";
    case 507: return "Al servidor le queda poco espacio en disco";
    case 501: return "El servidor no tiene el buscador (actualiza sus herramientas)";
    case 404: case 405: return "La dirección de Netlify no es la de la API";
    case 502: case 504: return "Netlify no pudo hablar con el servidor, prueba otra vez";
    case 503: return "El servidor de descargas está apagado";
    default: return "Error del servidor";
    }
}
