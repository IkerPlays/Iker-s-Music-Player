/* Actualizaciones desde las releases de GitHub (.3dsx o .cia según cómo se abrió). */
#include "updater.h"
#include "core.h"
#include "net.h"
#include <cJSON.h>
#include <mbedtls/sha256.h>
#include <sys/stat.h>
#include <unistd.h>

#define PENDING UPDATE_DIR "/pending.bin"
#define PENDING_INFO UPDATE_DIR "/pending.txt"
#define CHUNK (128 * 1024)

static Thread thread;
static LightLock lock;
static LightEvent wake;
static volatile bool quit;
static bool wanted, wantDev, wantDownload;
static UpdateState state;
static char self[PATH_LEN] = "sdmc:/3ds/IkersMusic.3dsx";

static const char *extension(void) { return envIsHomebrew() ? ".3dsx" : ".cia"; }

static void publish(UpdateStatus status, const char *version)
{
    LightLock_Lock(&lock);
    state.status = status;
    if (version) {
        snprintf(state.version, sizeof(state.version), "%s", version);
        state.dev = strstr(version, "-dev.") != NULL;
    }
    state.percent = 0;
    LightLock_Unlock(&lock);
}

static void progress(int percent)
{
    LightLock_Lock(&lock);
    state.percent = percent;
    LightLock_Unlock(&lock);
}

/* La versión y el tipo de lo que quedó descargado. */
static bool pending_info(char *version, size_t size)
{
    FILE *f = fopen(PENDING_INFO, "r");
    if (!f) return false;
    char v[32] = "", ext[8] = "";
    int n = fscanf(f, "%31s %7s", v, ext);
    fclose(f);
    struct stat st;
    if (n != 2 || strcmp(ext, extension()) || !version_newer(v, APP_VERSION) || stat(PENDING, &st)) {
        remove(PENDING);
        remove(PENDING_INFO);
        return false;
    }
    snprintf(version, size, "%s", v);
    return true;
}

bool updater_pending(void)
{
    char version[32];
    if (!pending_info(version, sizeof(version))) return false;
    publish(UPDATE_READY, version);
    return true;
}

static bool verify(const char *path, const char *digest)
{
    if (strncmp(digest, "sha256:", 7)) return true; /* GitHub no lo dio */
    FILE *f = fopen(path, "rb");
    if (!f) return false;
    static unsigned char block[16 * 1024];
    unsigned char sum[32];
    mbedtls_sha256_context ctx;
    mbedtls_sha256_init(&ctx);
    mbedtls_sha256_starts(&ctx, 0);
    size_t n;
    while ((n = fread(block, 1, sizeof(block), f))) mbedtls_sha256_update(&ctx, block, n);
    mbedtls_sha256_finish(&ctx, sum);
    mbedtls_sha256_free(&ctx);
    fclose(f);
    char hex[65];
    for (int i = 0; i < 32; i++) snprintf(hex + i * 2, 3, "%02x", sum[i]);
    return !strcasecmp(hex, digest + 7);
}

static void check(bool devbuilds, bool download)
{
    publish(UPDATE_CHECKING, NULL);
    char *text = net_get(devbuilds
        ? "https://api.github.com/repos/" APP_REPO "/releases?per_page=10"
        : "https://api.github.com/repos/" APP_REPO "/releases/latest");
    cJSON *json = text ? cJSON_Parse(text) : NULL;
    free(text);
    if (!json) {
        publish(UPDATE_ERROR, NULL);
        return;
    }
    char best[32] = "", url[600] = "", digest[80] = "";
    bool array = cJSON_IsArray(json);
    for (int i = 0; i < (array ? cJSON_GetArraySize(json) : 1); i++) {
        const cJSON *release = array ? cJSON_GetArrayItem(json, i) : json;
        const char *tag = cJSON_GetStringValue(cJSON_GetObjectItemCaseSensitive(release, "tag_name"));
        if (!tag || cJSON_IsTrue(cJSON_GetObjectItemCaseSensitive(release, "draft"))) continue;
        if (*tag == 'v') tag++;
        if (*best && !version_newer(tag, best)) continue;
        const cJSON *asset;
        cJSON_ArrayForEach(asset, cJSON_GetObjectItemCaseSensitive(release, "assets")) {
            const char *name = cJSON_GetStringValue(cJSON_GetObjectItemCaseSensitive(asset, "name"));
            const char *link = cJSON_GetStringValue(cJSON_GetObjectItemCaseSensitive(asset, "browser_download_url"));
            const char *sum = cJSON_GetStringValue(cJSON_GetObjectItemCaseSensitive(asset, "digest"));
            size_t have = name ? strlen(name) : 0, need = strlen(extension());
            if (!link || have < need || strcmp(name + have - need, extension())) continue;
            snprintf(best, sizeof(best), "%s", tag);
            snprintf(url, sizeof(url), "%s", link);
            snprintf(digest, sizeof(digest), "%s", sum ? sum : "");
        }
    }
    cJSON_Delete(json);

    if (!*best || !version_newer(best, APP_VERSION)) {
        publish(UPDATE_CURRENT, NULL);
        return;
    }
    char have[32];
    if (pending_info(have, sizeof(have)) && !strcmp(have, best)) {
        publish(UPDATE_READY, best);
        return;
    }
    if (strstr(best, "-dev.") && !download) {
        publish(UPDATE_AVAILABLE, best);
        return;
    }
    publish(UPDATE_DOWNLOADING, best);
    remove(PENDING_INFO);
    if (!net_download(url, PENDING, progress) || !verify(PENDING, digest)) {
        remove(PENDING);
        publish(UPDATE_ERROR, best);
        return;
    }
    FILE *f = fopen(PENDING_INFO, "w");
    if (!f) {
        publish(UPDATE_ERROR, best);
        return;
    }
    fprintf(f, "%s %s\n", best, extension());
    fclose(f);
    publish(UPDATE_READY, best);
}

static void run(void *arg)
{
    (void)arg;
    while (!quit) {
        LightEvent_Wait(&wake);
        LightLock_Lock(&lock);
        bool go = wanted, dev = wantDev, download = wantDownload;
        wanted = false;
        LightLock_Unlock(&lock);
        if (go && !quit) check(dev, download);
    }
}

bool updater_init(const char *selfPath)
{
    LightLock_Init(&lock);
    LightEvent_Init(&wake, RESET_ONESHOT);
    if (selfPath && !strncmp(selfPath, "sdmc:", 5)) snprintf(self, sizeof(self), "%s", selfPath);
    s32 priority = 0x30;
    svcGetThreadPriority(&priority, CUR_THREAD_HANDLE);
    thread = threadCreate(run, NULL, 128 * 1024, priority + 1, -2, false);
    return thread != NULL;
}

void updater_exit(void)
{
    if (!thread) return;
    quit = true;
    LightEvent_Signal(&wake);
    threadJoin(thread, U64_MAX);
    threadFree(thread);
    thread = NULL;
}

void updater_check(bool devbuilds, bool download)
{
    LightLock_Lock(&lock);
    wanted = true;
    wantDev = devbuilds;
    wantDownload = download;
    LightLock_Unlock(&lock);
    LightEvent_Signal(&wake);
}

UpdateState updater_state(void)
{
    LightLock_Lock(&lock);
    UpdateState copy = state;
    LightLock_Unlock(&lock);
    return copy;
}

static bool install_cia(void (*show)(int))
{
    FILE *file = fopen(PENDING, "rb");
    u8 *block = malloc(CHUNK);
    Handle cia = 0;
    bool ok = false;
    amInit();
    if (!file || !block || fseek(file, 0, SEEK_END)) goto out;
    u64 total = (u64)ftell(file), done = 0;
    rewind(file);
    if (R_FAILED(AM_StartCiaInstall(MEDIATYPE_SD, &cia))) goto out;
    while (done < total) {
        size_t n = fread(block, 1, CHUNK, file);
        u32 written = 0;
        if (!n || R_FAILED(FSFILE_Write(cia, &written, done, block, (u32)n, 0)) || written != n) break;
        done += n;
        if (show) show((int)(done * 100 / total));
    }
    if (done == total) ok = R_SUCCEEDED(AM_FinishCiaInstall(cia));
    else AM_CancelCIAInstall(cia);
out:
    amExit();
    if (file) fclose(file);
    free(block);
    return ok;
}

bool updater_install(void (*show)(int))
{
    char version[32];
    if (!pending_info(version, sizeof(version))) return false;
    bool ok;
    if (envIsHomebrew()) {
        if (!*self) return false; /* no sabemos dónde estamos: no tocar nada */
        char old[PATH_LEN + 8];
        snprintf(old, sizeof(old), "%s.old", self);
        remove(old);
        rename(self, old);
        ok = !rename(PENDING, self);
        if (ok) remove(old);
        else rename(old, self);
        if (show) show(100);
    } else {
        ok = install_cia(show);
    }
    /* Si falla no se reintenta en bucle: se vuelve a descargar. */
    remove(PENDING);
    remove(PENDING_INFO);
    return ok;
}
