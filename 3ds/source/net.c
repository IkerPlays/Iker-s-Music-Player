#include "net.h"
#include <curl/curl.h>
#include <malloc.h>

#define SOC_SIZE 0x100000
#define TEXT_MAX (2 * 1024 * 1024)

static u32 *buffer;
static bool ready, soc, ssl;
static volatile bool stopping;
/* Una transferencia a la vez: la TLS de la consola no da para más. */
static LightLock lock;

bool net_init(void)
{
    LightLock_Init(&lock);
    buffer = memalign(0x1000, SOC_SIZE);
    if (!buffer || R_FAILED(socInit(buffer, SOC_SIZE))) return false;
    soc = true;
    if (R_FAILED(sslcInit(0))) return false;
    ssl = true;
    ready = curl_global_init(CURL_GLOBAL_DEFAULT) == CURLE_OK;
    return ready;
}

void net_exit(void)
{
    if (ready) curl_global_cleanup();
    if (ssl) sslcExit();
    if (soc) socExit();
    free(buffer);
    ready = ssl = soc = false;
}

void net_stop(void) { stopping = true; }

typedef struct {
    char *text;
    size_t length;
    FILE *file;
    void (*progress)(int);
} Transfer;

static size_t on_data(char *data, size_t size, size_t count, void *user)
{
    Transfer *t = user;
    size_t n = size * count;
    if (t->file) return fwrite(data, 1, n, t->file);
    if (t->length + n > TEXT_MAX) return 0;
    char *grown = realloc(t->text, t->length + n + 1);
    if (!grown) return 0;
    t->text = grown;
    memcpy(t->text + t->length, data, n);
    t->length += n;
    t->text[t->length] = 0;
    return n;
}

static int on_progress(void *user, curl_off_t total, curl_off_t now, curl_off_t ut, curl_off_t un)
{
    (void)ut;
    (void)un;
    Transfer *t = user;
    if (t->progress && total > 0) t->progress((int)(now * 100 / total));
    return stopping;
}

/* Petición a la API: método, clave en la cabecera y cuerpo JSON opcional. */
typedef struct {
    const char *method;
    const char *key;
    const char *body;
    long status;
    const char *range; /* «primero-último» (bytes) o NULL */
} Api;

static bool perform(const char *url, Transfer *t, long seconds, Api *api)
{
    if (!ready || stopping) return false;
    CURL *curl = curl_easy_init();
    if (!curl) return false;
    curl_easy_setopt(curl, CURLOPT_URL, url);
    curl_easy_setopt(curl, CURLOPT_USERAGENT, "IkersMusic-3DS/" APP_VERSION " (https://github.com/" APP_REPO ")");
    curl_easy_setopt(curl, CURLOPT_FOLLOWLOCATION, 1L);
    curl_easy_setopt(curl, CURLOPT_CAINFO, "romfs:/cacert.pem");
    curl_easy_setopt(curl, CURLOPT_CONNECTTIMEOUT, 15L);
    curl_easy_setopt(curl, CURLOPT_TIMEOUT, seconds);
    curl_easy_setopt(curl, CURLOPT_LOW_SPEED_LIMIT, 1L);
    curl_easy_setopt(curl, CURLOPT_LOW_SPEED_TIME, 30L);
    struct curl_slist *headers = NULL;
    if (api) {
        /* La API cuenta sus errores en el cuerpo (503 «offline», 401…): se leen, no se descartan. */
        char auth[256];
        snprintf(auth, sizeof(auth), "Authorization: Bearer %s", api->key);
        headers = curl_slist_append(headers, auth);
        if (api->range) {
            char rg[64];
            snprintf(rg, sizeof(rg), "Range: bytes=%s", api->range);
            headers = curl_slist_append(headers, rg);
        }
        if (api->body) headers = curl_slist_append(headers, "Content-Type: application/json");
        curl_easy_setopt(curl, CURLOPT_HTTPHEADER, headers);
        if (api->body) curl_easy_setopt(curl, CURLOPT_POSTFIELDS, api->body);
        if (strcmp(api->method, "GET")) curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, api->method);
        curl_easy_setopt(curl, CURLOPT_FOLLOWLOCATION, 0L); /* la clave nunca viaja a otro sitio */
    } else {
        curl_easy_setopt(curl, CURLOPT_FAILONERROR, 1L);
    }
    curl_easy_setopt(curl, CURLOPT_NOSIGNAL, 1L);
    curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, on_data);
    curl_easy_setopt(curl, CURLOPT_WRITEDATA, t);
    curl_easy_setopt(curl, CURLOPT_NOPROGRESS, 0L);
    curl_easy_setopt(curl, CURLOPT_XFERINFOFUNCTION, on_progress);
    curl_easy_setopt(curl, CURLOPT_XFERINFODATA, t);
    LightLock_Lock(&lock);
    CURLcode result = curl_easy_perform(curl);
    LightLock_Unlock(&lock);
    if (api) curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &api->status);
    curl_slist_free_all(headers);
    curl_easy_cleanup(curl);
    return result == CURLE_OK;
}

char *net_get(const char *url)
{
    Transfer t = { 0 };
    if (!perform(url, &t, 30L, NULL)) {
        free(t.text);
        return NULL;
    }
    return t.text;
}

bool net_download(const char *url, const char *path, void (*progress)(int))
{
    Transfer t = { .file = fopen(path, "wb"), .progress = progress };
    if (!t.file) return false;
    bool ok = perform(url, &t, 0L, NULL);
    if (fclose(t.file)) ok = false;
    if (!ok) remove(path);
    return ok;
}

void net_escape(const char *in, char *out, size_t size)
{
    size_t n = 0;
    for (const unsigned char *p = (const unsigned char *)in; *p && n + 4 < size; p++) {
        if ((*p >= 'a' && *p <= 'z') || (*p >= 'A' && *p <= 'Z') || (*p >= '0' && *p <= '9') || strchr("-_.~", *p))
            out[n++] = (char)*p;
        else
            n += (size_t)snprintf(out + n, size - n, "%%%02X", *p);
    }
    out[n] = 0;
}

char *net_api(const char *method, const char *url, const char *key, const char *body, long *status)
{
    Transfer t = { 0 };
    Api api = { method, key, body, 0 };
    bool ok = perform(url, &t, 40L, &api);
    if (status) *status = ok ? api.status : 0;
    if (!ok) {
        free(t.text);
        return NULL;
    }
    if (!t.text) t.text = calloc(1, 1);
    return t.text;
}

bool net_download_api(const char *url, const char *key, const char *path, void (*progress)(int), long *status)
{
    Transfer t = { .file = fopen(path, "wb"), .progress = progress };
    if (!t.file) return false;
    Api api = { "GET", key, NULL, 0 };
    bool ok = perform(url, &t, 0L, &api);
    if (fclose(t.file)) ok = false;
    if (status) *status = ok ? api.status : 0;
    if (!ok || api.status != 200) {
        remove(path);
        return false;
    }
    return true;
}

bool net_download_api_range(const char *url, const char *key, const char *path, long first, long last, void (*progress)(int), long *status)
{
    Transfer t = { .file = fopen(path, "wb"), .progress = progress };
    if (!t.file) return false;
    char range[48];
    snprintf(range, sizeof(range), "%ld-%ld", first, last);
    Api api = { "GET", key, NULL, 0, range };
    bool ok = perform(url, &t, 0L, &api);
    if (fclose(t.file)) ok = false;
    if (status) *status = ok ? api.status : 0;
    if (!ok || (api.status != 206 && api.status != 200)) {
        remove(path);
        return false;
    }
    return true;
}
