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

static bool perform(const char *url, Transfer *t, long seconds)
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
    curl_easy_setopt(curl, CURLOPT_FAILONERROR, 1L);
    curl_easy_setopt(curl, CURLOPT_NOSIGNAL, 1L);
    curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, on_data);
    curl_easy_setopt(curl, CURLOPT_WRITEDATA, t);
    curl_easy_setopt(curl, CURLOPT_NOPROGRESS, 0L);
    curl_easy_setopt(curl, CURLOPT_XFERINFOFUNCTION, on_progress);
    curl_easy_setopt(curl, CURLOPT_XFERINFODATA, t);
    LightLock_Lock(&lock);
    CURLcode result = curl_easy_perform(curl);
    LightLock_Unlock(&lock);
    curl_easy_cleanup(curl);
    return result == CURLE_OK;
}

char *net_get(const char *url)
{
    Transfer t = { 0 };
    if (!perform(url, &t, 30L)) {
        free(t.text);
        return NULL;
    }
    return t.text;
}

bool net_download(const char *url, const char *path, void (*progress)(int))
{
    Transfer t = { .file = fopen(path, "wb"), .progress = progress };
    if (!t.file) return false;
    bool ok = perform(url, &t, 0L);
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
