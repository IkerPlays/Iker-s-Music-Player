/* Un hilo decodifica y llena los buffers de ndsp. */
#include "audio.h"
#include <math.h>
#include <strings.h>

#define DR_MP3_IMPLEMENTATION
#define DR_MP3_NO_SIMD
#include "dr_mp3.h"
#define DR_FLAC_IMPLEMENTATION
#define DR_FLAC_NO_SIMD
#include "dr_flac.h"
#define DR_WAV_IMPLEMENTATION
#include "dr_wav.h"
#include <opus/opusfile.h>
#include <tremor/ivorbisfile.h>

#define BUFFERS 6
#define FRAMES 4096

typedef enum { KIND_NONE, KIND_MP3, KIND_FLAC, KIND_WAV, KIND_OGG, KIND_OPUS } Kind;

const char *const EQ_NAMES[EQ_PRESETS] = { "Plano", "Más graves", "Voces", "Más agudos", "Fiesta" };
static const float EQ_DB[EQ_PRESETS][5] = {
    { 0, 0, 0, 0, 0 }, { 6, 4, 0, 0, 0 }, { -2, 0, 4, 3, 0 }, { 0, 0, 0, 3, 6 }, { 5, 2, -1, 2, 4 } };
static const float EQ_HZ[5] = { 60, 230, 910, 3600, 12000 };

static bool ready;
static Thread thread;
static volatile bool quit;
static LightLock lock;

/* Peticiones (con lock). */
static char wantPath[PATH_LEN];
static bool wantLoad, wantStop;
static int wantSeek = -1;
static AudioState state;
static float levels[BARS];
static float volume = 1.0f;
static int eqPreset;
static bool eqDirty = true;

/* Solo del hilo. */
static Kind kind;
static drmp3 mp3;
static drflac *flac;
static drwav wav;
static OggVorbis_File ogg;
static OggOpusFile *opus;
static int channels = 2, rate = 44100;
static uint64_t decoded; /* muestras por canal desde el principio */
static ndspWaveBuf buffers[BUFFERS];
static uint64_t starts[BUFFERS];
static int16_t *memory;
static float coef[5][5], history[5][2][4];

static void close_source(void)
{
    if (kind == KIND_MP3) drmp3_uninit(&mp3);
    if (kind == KIND_FLAC) drflac_close(flac);
    if (kind == KIND_WAV) drwav_uninit(&wav);
    if (kind == KIND_OGG) ov_clear(&ogg);
    if (kind == KIND_OPUS) op_free(opus);
    kind = KIND_NONE;
}

/* Duración de un MP3 sin decodificarlo: cabecera Xing o tasa de bits. */
static int mp3_length(const char *path)
{
    static const short RATES[2][15] = {
        { 0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320 },
        { 0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160 } };
    FILE *f = fopen(path, "rb");
    if (!f) return 0;
    fseek(f, 0, SEEK_END);
    long size = ftell(f), start = 0;
    rewind(f);
    static uint8_t b[8192];
    if (fread(b, 1, 10, f) == 10 && !memcmp(b, "ID3", 3))
        start = 10 + ((b[6] & 127) << 21 | (b[7] & 127) << 14 | (b[8] & 127) << 7 | (b[9] & 127));
    fseek(f, start, SEEK_SET);
    size_t n = fread(b, 1, sizeof(b), f);
    fclose(f);
    for (size_t i = 0; i + 200 < n; i++) {
        if (b[i] != 0xFF || (b[i + 1] & 0xE6) != 0xE2) continue;
        int version = b[i + 1] >> 3 & 3, br = b[i + 2] >> 4, sr = b[i + 2] >> 2 & 3;
        if (version == 1 || br == 0 || br == 15 || sr == 3) continue;
        int hz = (int[]){ 44100, 48000, 32000 }[sr] >> (version == 3 ? 0 : version == 2 ? 1 : 2);
        int kbps = RATES[version == 3 ? 0 : 1][br];
        for (size_t k = i + 4; k < i + 44; k++)
            if ((!memcmp(b + k, "Xing", 4) || !memcmp(b + k, "Info", 4)) && (b[k + 7] & 1)) {
                uint32_t frames = (uint32_t)b[k + 8] << 24 | b[k + 9] << 16 | b[k + 10] << 8 | b[k + 11];
                return (int)((uint64_t)frames * (version == 3 ? 1152 : 576) * 1000 / hz);
            }
        return (int)((uint64_t)(size - start - (long)i) * 8 / kbps);
    }
    return 0;
}

static bool open_source(const char *path, int *duration)
{
    close_source();
    const char *dot = strrchr(path, '.');
    if (!dot) return false;
    *duration = 0;
    if (!strcasecmp(dot, ".mp3")) {
        if (!drmp3_init_file(&mp3, path, NULL)) return false;
        kind = KIND_MP3;
        channels = (int)mp3.channels;
        rate = (int)mp3.sampleRate;
        *duration = mp3_length(path);
    } else if (!strcasecmp(dot, ".flac")) {
        if (!(flac = drflac_open_file(path, NULL))) return false;
        kind = KIND_FLAC;
        channels = flac->channels;
        rate = (int)flac->sampleRate;
        *duration = flac->sampleRate ? (int)(flac->totalPCMFrameCount * 1000 / flac->sampleRate) : 0;
    } else if (!strcasecmp(dot, ".wav")) {
        if (!drwav_init_file(&wav, path, NULL)) return false;
        kind = KIND_WAV;
        channels = wav.channels;
        rate = (int)wav.sampleRate;
        *duration = wav.sampleRate ? (int)(wav.totalPCMFrameCount * 1000 / wav.sampleRate) : 0;
    } else if (!strcasecmp(dot, ".ogg")) {
        FILE *f = fopen(path, "rb");
        if (!f) return false;
        if (ov_open(f, &ogg, NULL, 0)) {
            fclose(f);
            return false;
        }
        kind = KIND_OGG;
        vorbis_info *info = ov_info(&ogg, -1);
        if (!info) {
            close_source();
            return false;
        }
        channels = info->channels;
        rate = (int)info->rate;
        *duration = (int)ov_time_total(&ogg, -1);
    } else if (!strcasecmp(dot, ".opus")) {
        int error;
        if (!(opus = op_open_file(path, &error))) return false;
        kind = KIND_OPUS;
        channels = 2;
        rate = 48000;
        ogg_int64_t total = op_pcm_total(opus, -1);
        *duration = total > 0 ? (int)(total / 48) : 0;
    }
    if (kind == KIND_NONE || channels < 1 || channels > 2 || rate < 8000) {
        close_source();
        return false;
    }
    return true;
}

static size_t decode(int16_t *out)
{
    size_t got = 0;
    switch (kind) {
    case KIND_MP3: return (size_t)drmp3_read_pcm_frames_s16(&mp3, FRAMES, out);
    case KIND_FLAC: return (size_t)drflac_read_pcm_frames_s16(flac, FRAMES, out);
    case KIND_WAV: return (size_t)drwav_read_pcm_frames_s16(&wav, FRAMES, out);
    case KIND_OGG:
        while (got < FRAMES) {
            int section;
            long bytes = ov_read(&ogg, (char *)(out + got * channels), (int)((FRAMES - got) * channels * 2), &section);
            if (bytes <= 0) break;
            got += (size_t)bytes / (channels * 2);
        }
        return got;
    case KIND_OPUS:
        while (got < FRAMES) {
            int n = op_read_stereo(opus, out + got * 2, (int)(FRAMES - got) * 2);
            if (n <= 0) break;
            got += (size_t)n;
        }
        return got;
    default: return 0;
    }
}

static void seek_to(int ms)
{
    uint64_t frame = (uint64_t)ms * rate / 1000;
    switch (kind) {
    case KIND_MP3: drmp3_seek_to_pcm_frame(&mp3, frame); break;
    case KIND_FLAC: drflac_seek_to_pcm_frame(flac, frame); break;
    case KIND_WAV: drwav_seek_to_pcm_frame(&wav, frame); break;
    case KIND_OGG: ov_time_seek(&ogg, ms); break;
    case KIND_OPUS: op_pcm_seek(opus, (ogg_int64_t)frame); break;
    default: break;
    }
    decoded = frame;
}

/* Filtros de pico (RBJ), Q = 1. */
static void eq_setup(int preset)
{
    for (int i = 0; i < 5; i++) {
        float a = powf(10.0f, EQ_DB[preset][i] / 40.0f);
        float w = 2.0f * 3.14159265f * fminf(EQ_HZ[i], rate * 0.45f) / rate;
        float alpha = sinf(w) / 2.0f, a0 = 1 + alpha / a;
        coef[i][0] = (1 + alpha * a) / a0;
        coef[i][1] = -2 * cosf(w) / a0;
        coef[i][2] = (1 - alpha * a) / a0;
        coef[i][3] = coef[i][1];
        coef[i][4] = (1 - alpha / a) / a0;
    }
    memset(history, 0, sizeof(history));
}

static void eq_run(int16_t *pcm, size_t frames, int preset)
{
    if (!preset) return;
    for (size_t n = 0; n < frames; n++)
        for (int c = 0; c < channels; c++) {
            float x = pcm[n * channels + c] * 0.7f; /* margen para no saturar */
            for (int i = 0; i < 5; i++) {
                float *h = history[i][c], *k = coef[i];
                float y = k[0] * x + k[1] * h[0] + k[2] * h[1] - k[3] * h[2] - k[4] * h[3];
                h[1] = h[0];
                h[0] = x;
                h[3] = h[2];
                h[2] = y;
                x = y;
            }
            pcm[n * channels + c] = (int16_t)(x > 32767 ? 32767 : x < -32768 ? -32768 : x);
        }
}

static void reset_channel(void)
{
    ndspChnReset(0);
    ndspChnSetInterp(0, NDSP_INTERP_LINEAR);
    ndspChnSetRate(0, (float)rate);
    ndspChnSetFormat(0, channels == 2 ? NDSP_FORMAT_STEREO_PCM16 : NDSP_FORMAT_MONO_PCM16);
    float mix[12] = { volume, volume };
    ndspChnSetMix(0, mix);
    for (int i = 0; i < BUFFERS; i++) buffers[i].status = NDSP_WBUF_FREE;
}

static void measure(const int16_t *pcm, size_t frames)
{
    float out[BARS];
    size_t n = frames < 512 ? frames : 512;
    for (int b = 0; b < BARS; b++) {
        float hz = 60.0f * powf(200.0f, (float)b / (BARS - 1));
        float k = 2.0f * cosf(2.0f * 3.14159265f * hz / rate), s1 = 0, s2 = 0;
        for (size_t i = 0; i < n; i++) {
            float s = pcm[i * channels] / 32768.0f + k * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        float power = n ? sqrtf(fmaxf(0, s1 * s1 + s2 * s2 - k * s1 * s2)) / n : 0;
        out[b] = fminf(1.0f, sqrtf(power * 6.0f));
    }
    LightLock_Lock(&lock);
    memcpy(levels, out, sizeof(levels));
    LightLock_Unlock(&lock);
}

static void run(void *arg)
{
    (void)arg;
    bool ended = false;
    int preset = 0, shown = -1;
    while (!quit) {
        char path[PATH_LEN];
        LightLock_Lock(&lock);
        bool load = wantLoad, stop = wantStop;
        int seek = wantSeek;
        wantLoad = wantStop = false;
        wantSeek = -1;
        if (load) snprintf(path, sizeof(path), "%s", wantPath);
        bool paused = state.paused;
        bool dirty = eqDirty;
        preset = eqPreset;
        eqDirty = false;
        LightLock_Unlock(&lock);

        if (stop) {
            close_source();
            ndspChnReset(0);
        }
        if (load) {
            int duration = 0;
            ndspChnReset(0);
            bool ok = open_source(path, &duration);
            if (ok) {
                reset_channel();
                eq_setup(preset);
            }
            decoded = 0;
            ended = false;
            shown = -1;
            LightLock_Lock(&lock);
            state.loaded = ok;
            state.failed = !ok;
            state.duration = duration;
            state.position = 0;
            LightLock_Unlock(&lock);
        } else if (dirty && kind != KIND_NONE) {
            eq_setup(preset);
        }
        if (kind == KIND_NONE) {
            svcSleepThread(10000000);
            continue;
        }
        if (seek >= 0) {
            reset_channel();
            seek_to(seek);
            ended = false;
            shown = -1;
        }
        ndspChnSetPaused(0, paused);

        int playing = -1, busy = 0;
        for (int i = 0; i < BUFFERS; i++) {
            ndspWaveBuf *w = &buffers[i];
            if (w->status == NDSP_WBUF_PLAYING) playing = i;
            if (w->status == NDSP_WBUF_QUEUED || w->status == NDSP_WBUF_PLAYING) busy++;
        }
        for (int i = 0; i < BUFFERS && !ended; i++) {
            ndspWaveBuf *w = &buffers[i];
            if (w->status != NDSP_WBUF_FREE && w->status != NDSP_WBUF_DONE) continue;
            int16_t *pcm = memory + (size_t)i * FRAMES * 2;
            size_t frames = decode(pcm);
            if (!frames) {
                ended = true;
                break;
            }
            eq_run(pcm, frames, preset);
            memset(w, 0, sizeof(*w));
            w->data_vaddr = pcm;
            w->nsamples = (u32)frames;
            starts[i] = decoded;
            decoded += frames;
            DSP_FlushDataCache(pcm, (u32)(frames * channels * 2));
            ndspChnWaveBufAdd(0, w);
            busy++;
        }
        if (playing >= 0) {
            uint64_t at = starts[playing] + ndspChnGetSamplePos(0);
            if (playing != shown) {
                measure(memory + (size_t)playing * FRAMES * 2, buffers[playing].nsamples);
                shown = playing;
            }
            LightLock_Lock(&lock);
            if (wantSeek < 0) state.position = (int)(at * 1000 / rate);
            LightLock_Unlock(&lock);
        }
        if (ended && !busy) {
            close_source();
            LightLock_Lock(&lock);
            state.loaded = false;
            state.finished = true;
            LightLock_Unlock(&lock);
        }
        svcSleepThread(8000000);
    }
    close_source();
}

bool audio_init(void)
{
    LightLock_Init(&lock);
    if (R_FAILED(ndspInit())) return false;
    memory = linearAlloc(BUFFERS * FRAMES * 2 * sizeof(int16_t));
    if (!memory) return false;
    ndspSetOutputMode(NDSP_OUTPUT_STEREO);
    s32 priority = 0x30;
    svcGetThreadPriority(&priority, CUR_THREAD_HANDLE);
    thread = threadCreate(run, NULL, 64 * 1024, priority - 1, -2, false);
    ready = thread != NULL;
    return ready;
}

void audio_exit(void)
{
    if (!ready) return;
    quit = true;
    threadJoin(thread, U64_MAX);
    threadFree(thread);
    ndspExit();
    linearFree(memory);
    ready = false;
}

void audio_play(const char *path)
{
    LightLock_Lock(&lock);
    snprintf(wantPath, sizeof(wantPath), "%s", path);
    wantLoad = true;
    wantSeek = -1;
    state.serial++;
    state.loaded = state.finished = state.failed = state.paused = false;
    state.position = state.duration = 0;
    memset(levels, 0, sizeof(levels));
    LightLock_Unlock(&lock);
}

void audio_stop(void)
{
    LightLock_Lock(&lock);
    wantStop = true;
    state.loaded = false;
    LightLock_Unlock(&lock);
}

void audio_pause(bool paused)
{
    LightLock_Lock(&lock);
    state.paused = paused;
    if (paused) memset(levels, 0, sizeof(levels));
    LightLock_Unlock(&lock);
}

void audio_seek(int ms)
{
    LightLock_Lock(&lock);
    if (ms < 0) ms = 0;
    if (state.duration && ms > state.duration - 1000) ms = state.duration > 1000 ? state.duration - 1000 : 0;
    wantSeek = ms;
    state.position = ms;
    LightLock_Unlock(&lock);
}

void audio_volume(float v)
{
    volume = v;
    float mix[12] = { v, v };
    if (ready) ndspChnSetMix(0, mix);
}

void audio_eq(int preset)
{
    LightLock_Lock(&lock);
    eqPreset = preset >= 0 && preset < EQ_PRESETS ? preset : 0;
    eqDirty = true;
    LightLock_Unlock(&lock);
}

AudioState audio_state(void)
{
    LightLock_Lock(&lock);
    AudioState copy = state;
    LightLock_Unlock(&lock);
    return copy;
}

void audio_levels(float out[BARS])
{
    LightLock_Lock(&lock);
    memcpy(out, levels, sizeof(levels));
    LightLock_Unlock(&lock);
}
