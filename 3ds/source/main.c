/* Iker's Music Player para 3DS: arriba lo que suena y la letra, abajo el control. */
#include "app.h"
#include "audio.h"
#include "gfx.h"
#include "library.h"
#include "lyrics.h"
#include "net.h"
#include "updater.h"
#include <math.h>
#include <strings.h>
#include <sys/stat.h>
#include <time.h>

u32 __stacksize__ = 0x40000;

#define RGBA(r, g, b, a) C2D_Color32(r, g, b, a)
#define WHITE RGBA(0xF5, 0xF3, 0xFF, 0xFF)
#define DIM RGBA(0xA9, 0xA3, 0xC4, 0xFF)
#define BG RGBA(0x0E, 0x0B, 0x1A, 0xFF)
#define PANEL RGBA(0x1C, 0x17, 0x30, 0xFF)

#define TAB_H 30.0f
#define ROW_H 36.0f
#define MAX_ROWS 3
#define LYRIC_W 232.0f
#define LYRIC_SCALE 0.6f

enum { TAB_SONGS, TAB_CONTROL, TAB_LYRICS, TAB_SETTINGS, TABS };
static const char *const TAB_NAMES[TABS] = { "Canciones", "Control", "Letra", "Ajustes" };

typedef struct {
    int rows;
    float y, height;
    char text[MAX_ROWS][128];
} Block;

static C3D_RenderTarget *top, *bottom;
static int tab = TAB_SONGS;
static float tabX;

static int *list, listCount;   /* canciones visibles (índices) */
static int *order, orderPos;   /* cola de reproducción */
static int current = -1, cursor;
static float scroll, scrollGoal, velocity;
static char filter[64];
static bool onlyFavorites;

static Cover cover;
static float coverIn;
static uint32_t serial, requested;
static int failures;

static Lyrics lyrics;
static Block *blocks;
static float lyricY, lyricListY;
static int offsetMs;
static bool lyricFollow = true;

static float bars[BARS];
static char toast[160];
static float toastTime;
static UpdateStatus lastUpdate;
static int settingsCursor;
static float settingsScroll;
static bool quit, netOk, audioOk;

static void say(const char *text)
{
    snprintf(toast, sizeof(toast), "%s", text);
    toastTime = 3.5f;
}

static float approach(float value, float goal, float speed)
{
    float next = value + (goal - value) * speed;
    return fabsf(goal - next) < 0.3f ? goal : next;
}

/* ---- lista y cola ---- */

static bool contains(const char *text, const char *needle)
{
    char a[320], b[96];
    text_normalize(text, a, sizeof(a));
    text_normalize(needle, b, sizeof(b));
    return strstr(a, b) != NULL;
}

static void rebuild_list(void)
{
    listCount = 0;
    for (int i = 0; i < g_songCount; i++) {
        Song *s = &g_songs[i];
        if (onlyFavorites && !s->favorite) continue;
        if (*filter) {
            library_tags(i);
            if (!contains(s->title, filter) && !contains(s->artist, filter) && !contains(s->path, filter)) continue;
        }
        list[listCount++] = i;
    }
    cursor = 0;
    scroll = scrollGoal = velocity = 0;
}

/* La cola son las canciones visibles; `first` queda la primera si es aleatoria. */
static void make_queue(int first)
{
    for (int i = 0; i < listCount; i++) order[i] = list[i];
    orderPos = 0;
    if (g_config.shuffle)
        for (int i = listCount - 1; i > 0; i--) {
            int j = rand() % (i + 1), t = order[i];
            order[i] = order[j];
            order[j] = t;
        }
    for (int i = 0; i < listCount; i++)
        if (order[i] == first) {
            if (g_config.shuffle) order[i] = order[0], order[0] = first;
            else orderPos = i;
        }
}

static int queueCount;

static void free_lyrics(void)
{
    lrc_free(&lyrics.lrc);
    lyrics.status = LYRICS_NONE;
    lyrics.cut = false;
    free(blocks);
    blocks = NULL;
    lyricY = lyricListY = 0;
    lyricFollow = true;
}

static void play_song(int index)
{
    if (index < 0 || index >= g_songCount) return;
    current = index;
    library_tags(index);
    Song *s = &g_songs[index];
    free_lyrics();
    size_t size = 0;
    uint8_t *image = cover_load(s->path, &size);
    cover_set(&cover, image, size);
    free(image);
    coverIn = 0;
    offsetMs = offset_load(s->path);
    audio_play(s->path);
    serial = audio_state().serial;
}

static void play_from_list(int row)
{
    if (row < 0 || row >= listCount) return;
    queueCount = listCount;
    make_queue(list[row]);
    failures = 0;
    play_song(list[row]);
}

static void step(int direction, bool automatic)
{
    if (!queueCount) return;
    if (direction < 0 && !automatic && audio_state().position > 3000) {
        audio_seek(0);
        return;
    }
    if (automatic && g_config.repeat == 2) {
        play_song(current);
        return;
    }
    int next = orderPos + direction;
    if (next < 0 || next >= queueCount) {
        if (automatic && g_config.repeat == 0) return;
        next = (next + queueCount) % queueCount;
    }
    orderPos = next;
    play_song(order[orderPos]);
}

static void toggle_pause(void)
{
    AudioState a = audio_state();
    if (a.loaded) audio_pause(!a.paused);
    else if (current >= 0) play_song(current);
    else if (listCount) play_from_list(cursor);
}

static void rescan(void)
{
    audio_stop();
    free_lyrics();
    current = -1;
    queueCount = 0;
    filter[0] = 0;
    onlyFavorites = false;
    library_scan();
    free(list);
    free(order);
    list = malloc((size_t)(g_songCount + 1) * sizeof(int));
    order = malloc((size_t)(g_songCount + 1) * sizeof(int));
    if (!list || !order) {
        /* Sin memoria: mejor una lista vacía que cerrarse. */
        free(list);
        free(order);
        list = order = NULL;
        g_songCount = 0;
    }
    rebuild_list();
}

static bool ask_text(const char *hint, const char *initial, char *out, size_t size)
{
    SwkbdState kb;
    char text[PATH_LEN];
    swkbdInit(&kb, SWKBD_TYPE_NORMAL, 2, (int)(size < sizeof(text) ? size : sizeof(text)) - 1);
    swkbdSetHintText(&kb, hint);
    swkbdSetInitialText(&kb, initial);
    if (swkbdInputText(&kb, text, size < sizeof(text) ? size : sizeof(text)) != SWKBD_BUTTON_RIGHT) return false;
    snprintf(out, size, "%s", text);
    return true;
}

/* ---- letra ---- */

static void layout_lyrics(void)
{
    free(blocks);
    blocks = calloc((size_t)lyrics.lrc.count + 1, sizeof(Block));
    if (!blocks) return;
    float y = 0;
    for (int i = 0; i < lyrics.lrc.count; i++) {
        Block *b = &blocks[i];
        const char *text = lyrics.lrc.lines[i].text;
        b->rows = text_wrap(*text ? text : "♪", LYRIC_SCALE, LYRIC_W, b->text, MAX_ROWS);
        if (!b->rows) b->rows = 1;
        b->y = y;
        b->height = b->rows * 18.0f;
        y += b->height + 9;
    }
}

static int active_line(int position)
{
    return lyrics.status == LYRICS_SYNCED ? lrc_active(&lyrics.lrc, position + offsetMs) : -1;
}

static void set_offset(int ms)
{
    offsetMs = ms;
    if (current >= 0) offset_save(g_songs[current].path, ms);
    char text[64];
    snprintf(text, sizeof(text), "Letra %+.2f s", ms / 1000.0);
    say(text);
}

static void find_lyrics(bool refresh)
{
    if (current < 0) return;
    AudioState a = audio_state();
    Song *s = &g_songs[current];
    free_lyrics();
    requested = serial;
    lyrics.status = LYRICS_SEARCHING;
    lyrics_request(serial, s->path, s->title, s->artist, a.duration, netOk && (g_config.autoLyrics || refresh), refresh);
}

static void update_logic(float dt)
{
    AudioState a = audio_state();
    if (a.serial == serial) {
        if (a.loaded && requested != serial) {
            failures = 0;
            find_lyrics(false);
        }
        if (a.failed) {
            say("No se puede reproducir ese archivo");
            serial = 0;
            if (++failures < 5 && failures < queueCount) step(1, true);
        } else if (a.finished) {
            serial = 0;
            step(1, true);
        }
    }

    Lyrics found;
    if (lyrics_take(&found)) {
        if (found.serial == requested && requested == audio_state().serial) {
            bool wasCut = lyrics.cut;
            free_lyrics();
            lyrics = found;
            if (lyrics.lrc.count) layout_lyrics();
            if (lyrics.cut && !wasCut && !offsetMs) say("Versión recortada: toca en Letra la frase que suena");
        } else {
            lrc_free(&found.lrc);
        }
    }

    UpdateState u = updater_state();
    if (u.status != lastUpdate) {
        char text[96];
        if (u.status == UPDATE_AVAILABLE) snprintf(text, sizeof(text), "Nueva devbuild %s (en Ajustes)", u.version), say(text);
        if (u.status == UPDATE_READY) snprintf(text, sizeof(text), "Actualización %s lista (en Ajustes)", u.version), say(text);
        lastUpdate = u.status;
    }

    float wanted[BARS];
    audio_levels(wanted);
    for (int i = 0; i < BARS; i++) bars[i] = wanted[i] > bars[i] ? wanted[i] : bars[i] * 0.9f;

    coverIn = fminf(1.0f, coverIn + dt * 4);
    if (toastTime > 0) toastTime -= dt;
    tabX += (tab * (320.0f / TABS) - tabX) * 0.3f;
}

/* ---- dibujo ---- */

static u32 mix(u32 a, u32 b, float t)
{
    u32 out = 0;
    for (int s = 0; s < 32; s += 8) {
        float x = (a >> s) & 255, y = (b >> s) & 255;
        out |= (u32)(x + (y - x) * t) << s;
    }
    return out;
}

static u32 accent(void) { return current >= 0 ? cover.accent : RGBA(0x8B, 0x5C, 0xF6, 0xFF); }

static void clock_text(int ms, char *out, size_t size)
{
    snprintf(out, size, "%d:%02d", ms / 60000, ms / 1000 % 60);
}

static void draw_bars(float x, float y, float w, float h, u32 color)
{
    float each = w / BARS;
    for (int i = 0; i < BARS; i++) {
        float height = 2 + bars[i] * h;
        round_rect(x + i * each, y - height, each - 2, height, 2, color);
    }
}

static void draw_top(void)
{
    u32 tint = mix(BG, accent(), 0.38f);
    C2D_DrawRectangle(0, 0, 0, 400, 240, tint, mix(BG, accent(), 0.16f), BG, BG);
    if (current < 0) {
        text_center(200, 80, 0.9f, WHITE, APP_NAME);
        text_center(200, 116, 0.55f, DIM, g_songCount ? "Elige una canción abajo" : "No hay música en la carpeta:");
        if (!g_songCount) text_center(200, 136, 0.5f, WHITE, g_config.music);
        if (!audioOk) text_center(200, 190, 0.45f, RGBA(255, 120, 120, 255), "Falta el firmware de audio (dspfirm.cdc)");
        return;
    }
    Song *s = &g_songs[current];
    AudioState a = audio_state();
    bool withLyrics = lyrics.lrc.count && blocks;

    float side = withLyrics ? 124 : 132;
    float cx = withLyrics ? 74 : 200, cy = withLyrics ? 14 : 14;
    float grow = 0.85f + 0.15f * (1 - (1 - coverIn) * (1 - coverIn));
    round_rect(cx - side / 2 + 3, cy + 5, side, side, 8, RGBA(0, 0, 0, 90));
    cover_draw(&cover, cx - side * grow / 2, cy + side * (1 - grow) / 2, side * grow);

    if (withLyrics) {
        text_clip(12, 146, 0.55f, WHITE, 126, s->title);
        text_clip(12, 164, 0.45f, DIM, 126, s->artist);
        draw_bars(12, 232, 124, 40, mix(accent(), WHITE, 0.25f));

        int active = active_line(a.position);
        float goal = 0;
        if (lyrics.status == LYRICS_SYNCED) {
            if (active >= 0) goal = blocks[active].y + blocks[active].height / 2;
        } else if (a.duration) {
            Block *last = &blocks[lyrics.lrc.count - 1];
            goal = (last->y + last->height) * a.position / a.duration;
        }
        lyricY = approach(lyricY, goal, 0.16f);
        for (int i = 0; i < lyrics.lrc.count; i++) {
            float y = 112 + blocks[i].y - lyricY;
            if (y > 244 || y + blocks[i].height < -4) continue;
            float distance = fabsf(y + blocks[i].height / 2 - 120) / 130.0f;
            u32 color = i == active ? WHITE : lyrics.status == LYRICS_PLAIN ? DIM
                        : RGBA(0xC9, 0xC3, 0xE0, (u8)(170 * fmaxf(0.15f, 1 - distance)));
            if (i == active) round_rect(147, y + 2, 3, blocks[i].height - 4, 1.5f, accent());
            for (int r = 0; r < blocks[i].rows; r++)
                text_draw(156, y + r * 18, LYRIC_SCALE, color, blocks[i].text[r]);
        }
    } else {
        float w = text_width(0.7f, s->title);
        if (w < 380) text_center(200, 152, 0.7f, WHITE, s->title);
        else text_clip(10, 152, 0.7f, WHITE, 380, s->title);
        text_center(200, 174, 0.5f, DIM, *s->artist ? s->artist : " ");
        const char *note = lyrics.status == LYRICS_SEARCHING ? "Buscando la letra..."
                           : lyrics.status == LYRICS_INSTRUMENTAL ? "Instrumental"
                           : lyrics.status == LYRICS_MISSING ? "Sin letra" : "";
        text_center(200, 190, 0.45f, mix(accent(), WHITE, 0.5f), note);
        draw_bars(40, 238, 320, 30, mix(accent(), WHITE, 0.25f));
    }
}

static void draw_songs(void)
{
    if (!listCount) {
        text_center(160, 90, 0.55f, DIM, *filter || onlyFavorites ? "Nada que mostrar (Y / SELECT)" : "Carpeta vacía");
    }
    scroll = approach(scroll, scrollGoal, 0.35f);
    int first = (int)(scroll / ROW_H), read = 0;
    for (int i = first < 0 ? 0 : first; i < listCount; i++) {
        float y = TAB_H + i * ROW_H - scroll;
        if (y > 240) break;
        int index = list[i];
        /* Pocas etiquetas por fotograma para no frenar el desplazamiento. */
        if (!g_songs[index].tagged && read < 2) library_tags(index), read++;
        Song *s = &g_songs[index];
        if (i == cursor) round_rect(3, y + 1, 314, ROW_H - 2, 7, PANEL);
        if (index == current) round_rect(8, y + 8, 4, ROW_H - 16, 2, accent());
        text_clip(18, y + 3, 0.55f, index == current ? mix(accent(), WHITE, 0.45f) : WHITE, 268, s->title);
        text_clip(18, y + 20, 0.42f, DIM, 268, *s->artist ? s->artist : "Artista desconocido");
        if (s->favorite) text_draw(296, y + 10, 0.55f, RGBA(0xFF, 0x6B, 0x9A, 0xFF), "♥");
    }
}

static void button(float x, float y, float r, const char *label, u32 color, float scale)
{
    C2D_DrawCircleSolid(x, y, 0.5f, r, color);
    text_center(x, y - 15 * scale, scale, WHITE, label);
}

static void chip(float x, float y, float w, const char *label, bool on)
{
    round_rect(x, y, w, 26, 13, on ? mix(PANEL, accent(), 0.7f) : PANEL);
    text_center(x + w / 2, y + 6, 0.45f, on ? WHITE : DIM, label);
}

static void draw_control(void)
{
    AudioState a = audio_state();
    char left[16], right[16];
    clock_text(a.position, left, sizeof(left));
    clock_text(a.duration, right, sizeof(right));
    if (current >= 0) {
        text_clip(14, 38, 0.6f, WHITE, 292, g_songs[current].title);
        text_clip(14, 58, 0.45f, DIM, 292, g_songs[current].artist);
    }
    float done = a.duration ? fminf(1.0f, (float)a.position / a.duration) : 0;
    round_rect(14, 92, 292, 8, 4, PANEL);
    round_rect(14, 92, 8 + 284 * done, 8, 4, accent());
    C2D_DrawCircleSolid(18 + 284 * done, 96, 0.5f, 8, WHITE);
    text_draw(14, 106, 0.45f, DIM, left);
    text_draw(306 - text_width(0.45f, right), 106, 0.45f, DIM, right);

    button(80, 148, 22, "|<", PANEL, 0.6f);
    button(160, 148, 30, a.loaded && !a.paused ? "II" : ">", accent(), 0.8f);
    button(240, 148, 22, ">|", PANEL, 0.6f);

    chip(8, 190, 98, "Aleatorio", g_config.shuffle);
    chip(111, 190, 98, g_config.repeat == 2 ? "Repetir una" : "Repetir", g_config.repeat);
    chip(214, 190, 98, "Favorita", current >= 0 && g_songs[current].favorite);
    text_center(160, 221, 0.4f, DIM, "L/R cambiar  ·  ←→ 10 s  ·  START salir");
}

static void draw_lyrics_tab(void)
{
    if (!lyrics.lrc.count || !blocks) {
        const char *note = lyrics.status == LYRICS_SEARCHING ? "Buscando la letra..."
                           : lyrics.status == LYRICS_INSTRUMENTAL ? "Canción instrumental"
                           : current < 0 ? "Nada sonando" : "No se encontró letra";
        text_center(160, 100, 0.6f, DIM, note);
        if (current >= 0 && lyrics.status == LYRICS_MISSING) chip(90, 140, 140, "Buscar otra vez (Y)", true);
        return;
    }
    int active = active_line(audio_state().position);
    if (lyricFollow && active >= 0) lyricListY = approach(lyricListY, blocks[active].y - 70, 0.14f);
    for (int i = 0; i < lyrics.lrc.count; i++) {
        float y = TAB_H + 6 + blocks[i].y - lyricListY;
        if (y > 214 || y + blocks[i].height < TAB_H - 20) continue;
        if (i == active) round_rect(6, y - 3, 308, blocks[i].height + 5, 7, mix(PANEL, accent(), 0.45f));
        for (int r = 0; r < blocks[i].rows; r++)
            text_center(160, y + r * 18, LYRIC_SCALE, i == active ? WHITE : DIM, blocks[i].text[r]);
    }
    C2D_DrawRectSolid(0, 212, 0.5f, 320, 28, BG);
    if (lyrics.status == LYRICS_SYNCED) {
        chip(8, 213, 70, "-0,25 s", false);
        chip(84, 213, 152, "Toca la frase que suena", false);
        chip(242, 213, 70, "+0,25 s", false);
    } else {
        text_center(160, 218, 0.45f, DIM, "Letra sin tiempos");
    }
}

#define SETTINGS 11

static void setting_label(int i, char *out, size_t size)
{
    UpdateState u = updater_state();
    switch (i) {
    case 0:
        if (u.status == UPDATE_CHECKING) snprintf(out, size, "Buscando actualizaciones...");
        else if (u.status == UPDATE_DOWNLOADING) snprintf(out, size, "Descargando %s: %d %%", u.version, u.percent);
        else if (u.status == UPDATE_READY) snprintf(out, size, "Instalar %s ahora", u.version);
        else if (u.status == UPDATE_AVAILABLE) snprintf(out, size, "Descargar devbuild %s", u.version);
        else if (u.status == UPDATE_CURRENT) snprintf(out, size, "Al día (%s)", APP_VERSION);
        else if (u.status == UPDATE_ERROR) snprintf(out, size, "No se pudo comprobar. Reintentar");
        else snprintf(out, size, "Buscar actualizaciones");
        break;
    case 1: snprintf(out, size, "Devbuilds (versiones de prueba): %s", g_config.devbuilds ? "Sí" : "No"); break;
    case 2: snprintf(out, size, "Buscar letras en internet: %s", g_config.autoLyrics ? "Sí" : "No"); break;
    case 3: snprintf(out, size, "Buscar otra vez esta letra"); break;
    case 4: snprintf(out, size, "Ecualizador: %s", EQ_NAMES[g_config.eq % EQ_PRESETS]); break;
    case 5: snprintf(out, size, "Buscar canción..."); break;
    case 6: snprintf(out, size, "Solo favoritas: %s", onlyFavorites ? "Sí" : "No"); break;
    case 7: snprintf(out, size, "Carpeta: %s", g_config.music); break;
    case 8: snprintf(out, size, "Volver a leer la música"); break;
    case 9: snprintf(out, size, "Salir"); break;
    default: snprintf(out, size, "%s %s · Iker's Studio", APP_NAME, APP_VERSION); break;
    }
}

static void draw_settings(void)
{
    float goal = settingsCursor > 5 ? (settingsCursor - 5) * 33.0f : 0;
    settingsScroll = approach(settingsScroll, goal, 0.3f);
    for (int i = 0; i < SETTINGS; i++) {
        float y = TAB_H + 4 + i * 33 - settingsScroll;
        if (y > 240 || y < TAB_H - 30) continue;
        char label[PATH_LEN + 32];
        setting_label(i, label, sizeof(label));
        if (i < SETTINGS - 1) round_rect(6, y, 308, 29, 8, i == settingsCursor ? mix(PANEL, accent(), 0.5f) : PANEL);
        text_clip(16, y + 6, 0.48f, i < SETTINGS - 1 ? WHITE : DIM, 290, label);
    }
}

static void draw_bottom(void)
{
    C2D_DrawRectSolid(0, 0, 0, 320, 240, BG);
    if (tab == TAB_SONGS) draw_songs();
    else if (tab == TAB_CONTROL) draw_control();
    else if (tab == TAB_LYRICS) draw_lyrics_tab();
    else draw_settings();

    C2D_DrawRectSolid(0, 0, 0.5f, 320, TAB_H, PANEL);
    round_rect(tabX + 10, TAB_H - 4, 320.0f / TABS - 20, 3, 1.5f, accent());
    for (int i = 0; i < TABS; i++)
        text_center((i + 0.5f) * 320 / TABS, 7, 0.45f, i == tab ? WHITE : DIM, TAB_NAMES[i]);
    UpdateStatus u = updater_state().status;
    if (u == UPDATE_READY || u == UPDATE_AVAILABLE) C2D_DrawCircleSolid(312, 7, 0.5f, 4, RGBA(0xFF, 0x6B, 0x6B, 0xFF));

    if (toastTime > 0) {
        float in = fminf(1.0f, fminf((3.5f - toastTime) * 6, toastTime * 4));
        float y = 240 - 36 * in;
        round_rect(10, y, 300, 28, 14, mix(accent(), BG, 0.25f));
        text_center(160, y + 7, 0.43f, WHITE, toast);
    }
}

static void draw(void)
{
    C3D_FrameBegin(C3D_FRAME_SYNCDRAW);
    gfx_frame();
    C2D_TargetClear(top, BG);
    C2D_SceneBegin(top);
    draw_top();
    C2D_TargetClear(bottom, BG);
    C2D_SceneBegin(bottom);
    draw_bottom();
    C3D_FrameEnd(0);
}

static void install_screen(int percent)
{
    C3D_FrameBegin(C3D_FRAME_SYNCDRAW);
    gfx_frame();
    C2D_TargetClear(top, BG);
    C2D_SceneBegin(top);
    text_center(200, 90, 0.7f, WHITE, "Actualizando Iker's Music Player");
    round_rect(60, 130, 280, 10, 5, PANEL);
    round_rect(60, 130, 10 + 270 * percent / 100.0f, 10, 5, RGBA(0x8B, 0x5C, 0xF6, 0xFF));
    text_center(200, 150, 0.5f, DIM, "No apagues la consola");
    C2D_TargetClear(bottom, BG);
    C3D_FrameEnd(0);
}

/* ---- entrada ---- */

static void activate_setting(int i)
{
    UpdateState u = updater_state();
    switch (i) {
    case 0:
        if (!netOk) say("Sin conexión");
        else if (u.status == UPDATE_READY) quit = true; /* se instala al salir */
        else updater_check(g_config.devbuilds, u.status == UPDATE_AVAILABLE);
        break;
    case 1:
        g_config.devbuilds = !g_config.devbuilds;
        config_save();
        if (netOk) updater_check(g_config.devbuilds, false);
        break;
    case 2: g_config.autoLyrics = !g_config.autoLyrics; config_save(); break;
    case 3: find_lyrics(true); tab = TAB_LYRICS; break;
    case 4:
        g_config.eq = (g_config.eq + 1) % EQ_PRESETS;
        audio_eq(g_config.eq);
        config_save();
        break;
    case 5:
        if (ask_text("Título o artista", filter, filter, sizeof(filter))) rebuild_list(), tab = TAB_SONGS;
        break;
    case 6: onlyFavorites = !onlyFavorites; rebuild_list(); break;
    case 7:
        if (ask_text("Carpeta de música", g_config.music, g_config.music, sizeof(g_config.music))) {
            config_save();
            rescan();
        }
        break;
    case 8: rescan(); say("Música actualizada"); break;
    case 9: quit = true; break;
    }
}

static void toggle_favorite(int index)
{
    if (index < 0) return;
    g_songs[index].favorite = !g_songs[index].favorite;
    favorites_save();
    say(g_songs[index].favorite ? "Añadida a favoritas" : "Quitada de favoritas");
}

static void show_cursor(void)
{
    float y = cursor * ROW_H;
    if (y < scrollGoal) scrollGoal = y;
    if (y + ROW_H > scrollGoal + 240 - TAB_H) scrollGoal = y + ROW_H - (240 - TAB_H);
}

static float max_scroll(void)
{
    return fmaxf(0, listCount * ROW_H - (240 - TAB_H));
}

static void touch_tap(int x, int y)
{
    if (y < TAB_H) {
        tab = x * TABS / 320;
        return;
    }
    if (tab == TAB_SONGS) {
        int row = (int)((y - TAB_H + scroll) / ROW_H);
        if (row >= 0 && row < listCount) {
            cursor = row;
            if (x > 284) toggle_favorite(list[row]);
            else play_from_list(row);
        }
    } else if (tab == TAB_CONTROL) {
        AudioState a = audio_state();
        if (y >= 80 && y <= 112 && a.duration) audio_seek((int)((x - 18) / 284.0f * a.duration));
        else if (y >= 118 && y <= 180) {
            if (x < 115) step(-1, false);
            else if (x > 205) step(1, false);
            else toggle_pause();
        } else if (y >= 186 && y <= 218) {
            if (x < 108) {
                g_config.shuffle = !g_config.shuffle;
                config_save();
                if (current >= 0) queueCount = listCount, make_queue(current);
            } else if (x < 212) {
                g_config.repeat = (g_config.repeat + 1) % 3;
                config_save();
            } else {
                toggle_favorite(current);
            }
        }
    } else if (tab == TAB_LYRICS) {
        if (lyrics.status == LYRICS_MISSING) {
            if (y >= 140 && y <= 166) find_lyrics(true);
        } else if (lyrics.status == LYRICS_SYNCED && blocks) {
            if (y >= 212) {
                if (x < 80) set_offset(offsetMs - 250);
                else if (x > 240) set_offset(offsetMs + 250);
                return;
            }
            float at = y - TAB_H - 6 + lyricListY;
            for (int i = 0; i < lyrics.lrc.count; i++)
                if (at >= blocks[i].y - 4 && at < blocks[i].y + blocks[i].height + 5) {
                    set_offset(lyrics.lrc.lines[i].ms - audio_state().position);
                    lyricFollow = true;
                }
        }
    } else {
        int i = (int)((y - TAB_H - 4 + settingsScroll) / 33);
        if (i >= 0 && i < SETTINGS - 1) {
            settingsCursor = i;
            activate_setting(i);
        }
    }
}

static void input(u32 down, u32 held, u32 up)
{
    static touchPosition first, last;
    static bool touching, dragged;

    if (held & KEY_TOUCH) {
        touchPosition t;
        hidTouchRead(&t);
        if (down & KEY_TOUCH) {
            first = last = t;
            touching = true;
            dragged = false;
            velocity = 0;
        }
        if (touching) {
            if (abs(t.py - first.py) > 8 || abs(t.px - first.px) > 12) dragged = true;
            if (dragged) {
                float delta = (float)last.py - t.py;
                if (tab == TAB_SONGS) {
                    scroll = scrollGoal = fminf(max_scroll(), fmaxf(0, scroll + delta));
                    velocity = delta;
                } else if (tab == TAB_LYRICS && blocks && lyrics.lrc.count) {
                    lyricListY = fminf(blocks[lyrics.lrc.count - 1].y, fmaxf(-40, lyricListY + delta));
                    lyricFollow = false;
                }
            }
            last = t;
        }
    }
    if ((up & KEY_TOUCH) && touching) {
        touching = false;
        if (!dragged) touch_tap(first.px, first.py);
    }
    if (!touching && fabsf(velocity) > 0.4f) {
        scroll = scrollGoal = fminf(max_scroll(), fmaxf(0, scroll + velocity));
        velocity *= 0.93f;
    }

    if (down & KEY_START) quit = true;
    if (down & KEY_L) step(-1, false);
    if (down & KEY_R) step(1, false);
    if (down & KEY_B) toggle_pause();
    if (down & (KEY_DLEFT | KEY_CPAD_LEFT)) audio_seek(audio_state().position - 10000);
    if (down & (KEY_DRIGHT | KEY_CPAD_RIGHT)) audio_seek(audio_state().position + 10000);
    if (down & KEY_SELECT) {
        if (*filter || onlyFavorites) filter[0] = 0, onlyFavorites = false, rebuild_list();
        else tab = (tab + 1) % TABS;
    }
    if (down & KEY_X) {
        if (tab == TAB_SONGS) {
            if (ask_text("Título o artista", filter, filter, sizeof(filter))) rebuild_list();
        } else {
            tab = (tab + 1) % TABS;
        }
    }
    if (down & KEY_Y) {
        if (tab == TAB_SONGS && listCount) toggle_favorite(list[cursor]);
        else if (tab == TAB_LYRICS) find_lyrics(true);
        else toggle_favorite(current);
    }

    static int repeat;
    bool vertical = held & (KEY_UP | KEY_DOWN);
    repeat = vertical ? repeat + 1 : 0;
    bool move = (down & (KEY_UP | KEY_DOWN)) || (repeat > 18 && repeat % 4 == 0);
    int direction = held & KEY_UP ? -1 : 1;
    if (move && vertical) {
        if (tab == TAB_SONGS && listCount) {
            cursor = (cursor + direction + listCount) % listCount;
            show_cursor();
        } else if (tab == TAB_SETTINGS) {
            settingsCursor = (settingsCursor + direction + SETTINGS - 1) % (SETTINGS - 1);
        } else if (tab == TAB_LYRICS && lyrics.status == LYRICS_SYNCED) {
            set_offset(offsetMs + direction * 250);
        }
    }
    if (down & KEY_A) {
        if (tab == TAB_SONGS) play_from_list(cursor);
        else if (tab == TAB_SETTINGS) activate_setting(settingsCursor);
        else if (tab == TAB_CONTROL) toggle_pause();
        else lyricFollow = true;
    }
}

/* Tapa cerrada: la música sigue y las pantallas se apagan. */
static bool lid_closed(void)
{
    static bool off;
    u8 open = 1;
    PTMU_GetShellState(&open);
    if (off == !open) return off;
    off = !open;
    if (R_SUCCEEDED(gspLcdInit())) {
        if (off) GSPLCD_PowerOffAllBacklights();
        else GSPLCD_PowerOnAllBacklights();
        gspLcdExit();
    }
    return off;
}

int main(int argc, char **argv)
{
    mkdir("sdmc:/3ds", 0777);
    mkdir(DATA_DIR, 0777);
    mkdir(LYRICS_DIR, 0777);
    mkdir(UPDATE_DIR, 0777);
    srand((unsigned)time(NULL));
    osSetSpeedupEnable(true);

    gfxInitDefault();
    C3D_Init(C3D_DEFAULT_CMDBUF_SIZE);
    C2D_Init(C2D_DEFAULT_MAX_OBJECTS);
    C2D_Prepare();
    top = C2D_CreateScreenTarget(GFX_TOP, GFX_LEFT);
    bottom = C2D_CreateScreenTarget(GFX_BOTTOM, GFX_LEFT);
    gfx_init();
    ptmuInit();

    config_load();
    updater_init(argc > 0 ? argv[0] : NULL);

    bool relaunch = false;
    /* Quedó una actualización descargada: se instala antes de empezar. */
    if (updater_pending()) {
        aptSetHomeAllowed(false);
        bool ok = updater_install(install_screen);
        aptSetHomeAllowed(true);
        if (ok && !envIsHomebrew()) relaunch = true;
        else say(ok ? "Actualizada: se usará al volver a abrir" : "No se pudo instalar la actualización");
    }

    if (!relaunch) {
        romfsInit();
        netOk = net_init();
        audioOk = audio_init();
        if (audioOk) audio_eq(g_config.eq);
        lyrics_init();
        rescan();
        if (netOk) updater_check(g_config.devbuilds, false);

        u64 before = osGetTime(), checked = before;
        while (!quit && aptMainLoop()) {
            u64 now = osGetTime();
            float dt = fminf(0.1f, (now - before) / 1000.0f);
            before = now;
            if (netOk && now - checked > 30 * 60 * 1000) {
                checked = now;
                updater_check(g_config.devbuilds, false);
            }
            bool closed = lid_closed();
            hidScanInput();
            if (!closed) input(hidKeysDown(), hidKeysHeld(), hidKeysUp());
            update_logic(dt);
            AudioState a = audio_state();
            aptSetSleepAllowed(!(a.loaded && !a.paused));
            if (closed) svcSleepThread(100000000);
            else draw();
        }
        aptSetSleepAllowed(true);
        lid_closed();

        net_stop();
        updater_exit();
        lyrics_exit();
        audio_exit();
        free_lyrics();
        net_exit();
        romfsExit();

        /* Lo descargado se instala al salir con START o Ajustes. */
        if (quit && updater_state().status == UPDATE_READY) {
            bool restart = tab == TAB_SETTINGS && settingsCursor == 0;
            aptSetHomeAllowed(false);
            if (updater_install(install_screen) && restart && !envIsHomebrew()) relaunch = true;
            aptSetHomeAllowed(true);
        }
    } else {
        updater_exit();
    }

    if (relaunch) aptSetChainloaderToSelf();

    if (cover.loaded) C3D_TexDelete(&cover.tex);
    library_free();
    free(list);
    free(order);
    ptmuExit();
    gfx_exit();
    C2D_Fini();
    C3D_Fini();
    gfxExit();
    return 0;
}
