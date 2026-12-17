#include "gfx.h"

#define STBI_ONLY_JPEG
#define STBI_ONLY_PNG
#define STBI_NO_STDIO
#define STB_IMAGE_IMPLEMENTATION
#include "stb_image.h"

#define SIDE 128

static C2D_TextBuf buffer, measure;

bool gfx_init(void)
{
    buffer = C2D_TextBufNew(8192);
    measure = C2D_TextBufNew(1024);
    return buffer && measure;
}

void gfx_exit(void)
{
    C2D_TextBufDelete(buffer);
    C2D_TextBufDelete(measure);
}

void gfx_frame(void) { C2D_TextBufClear(buffer); }

void text_draw(float x, float y, float scale, u32 color, const char *s)
{
    C2D_Text text;
    C2D_TextParse(&text, buffer, s);
    C2D_TextOptimize(&text);
    C2D_DrawText(&text, C2D_WithColor, x, y, 0.5f, scale, scale, color);
}

float text_width(float scale, const char *s)
{
    C2D_Text text;
    float w = 0, h = 0;
    C2D_TextBufClear(measure);
    C2D_TextParse(&text, measure, s);
    C2D_TextGetDimensions(&text, scale, scale, &w, &h);
    return w;
}

void text_center(float cx, float y, float scale, u32 color, const char *s)
{
    text_draw(cx - text_width(scale, s) / 2, y, scale, color, s);
}

/* Cuántos bytes de `s` caben, sin partir un carácter UTF-8. */
static size_t fits(const char *s, float scale, float width, char *out, size_t size)
{
    size_t lo = 0, hi = strlen(s);
    if (hi >= size) hi = size - 1;
    while (lo < hi) {
        size_t mid = (lo + hi + 1) / 2, cut = mid;
        while (cut > 0 && ((unsigned char)s[cut] & 0xC0) == 0x80) cut--;
        memcpy(out, s, cut);
        out[cut] = 0;
        if (text_width(scale, out) <= width) lo = mid;
        else hi = mid - 1;
    }
    while (lo > 0 && ((unsigned char)s[lo] & 0xC0) == 0x80) lo--;
    memcpy(out, s, lo);
    out[lo] = 0;
    return lo;
}

void text_clip(float x, float y, float scale, u32 color, float width, const char *s)
{
    char out[200];
    if (text_width(scale, s) <= width) {
        text_draw(x, y, scale, color, s);
        return;
    }
    size_t n = fits(s, scale, width - text_width(scale, "..."), out, sizeof(out) - 4);
    strcpy(out + n, "...");
    text_draw(x, y, scale, color, out);
}

int text_wrap(const char *s, float scale, float width, char lines[][128], int max)
{
    int count = 0;
    while (*s && count < max) {
        size_t n = fits(s, scale, width, lines[count], 128);
        if (!n) break;
        if (s[n] && s[n] != ' ') {
            size_t space = n;
            while (space > 0 && s[space] != ' ') space--;
            if (space > 0) n = space;
        }
        memcpy(lines[count], s, n);
        lines[count][n] = 0;
        count++;
        s += n;
        while (*s == ' ') s++;
    }
    return count;
}

void round_rect(float x, float y, float w, float h, float r, u32 color)
{
    if (r > h / 2) r = h / 2;
    if (r > w / 2) r = w / 2;
    C2D_DrawRectSolid(x + r, y, 0.5f, w - 2 * r, h, color);
    C2D_DrawRectSolid(x, y + r, 0.5f, r, h - 2 * r, color);
    C2D_DrawRectSolid(x + w - r, y + r, 0.5f, r, h - 2 * r, color);
    C2D_DrawCircleSolid(x + r, y + r, 0.5f, r, color);
    C2D_DrawCircleSolid(x + w - r, y + r, 0.5f, r, color);
    C2D_DrawCircleSolid(x + r, y + h - r, 0.5f, r, color);
    C2D_DrawCircleSolid(x + w - r, y + h - r, 0.5f, r, color);
}

/* La textura va en mosaicos de 8x8 en orden Z. */
static u32 morton(u32 x, u32 y)
{
    u32 i = (x & 7) | ((y & 7) << 8);
    i = (i ^ (i << 2)) & 0x1313;
    i = (i ^ (i << 1)) & 0x1515;
    return (i | (i >> 7)) & 0x3F;
}

void cover_set(Cover *c, const uint8_t *image, size_t size)
{
    if (c->loaded) C3D_TexDelete(&c->tex);
    c->loaded = false;
    c->accent = C2D_Color32(0x8B, 0x5C, 0xF6, 0xFF);
    int w, h, n;
    if (!image || !stbi_info_from_memory(image, (int)size, &w, &h, &n) || w > 1600 || h > 1600) return;
    uint8_t *pixels = stbi_load_from_memory(image, (int)size, &w, &h, &n, 4);
    if (!pixels) return;
    if (!C3D_TexInit(&c->tex, SIDE, SIDE, GPU_RGBA8)) {
        stbi_image_free(pixels);
        return;
    }
    u32 *out = c->tex.data;
    uint64_t sum[3] = { 0 }, weight = 0;
    for (u32 y = 0; y < SIDE; y++)
        for (u32 x = 0; x < SIDE; x++) {
            const uint8_t *p = pixels + 4 * ((size_t)(y * h / SIDE) * w + x * w / SIDE);
            u32 at = (y >> 3) * (SIDE >> 3) + (x >> 3);
            out[at * 64 + morton(x, y)] = (u32)p[0] << 24 | p[1] << 16 | p[2] << 8 | 0xFF;
            int hi = p[0] > p[1] ? (p[0] > p[2] ? p[0] : p[2]) : (p[1] > p[2] ? p[1] : p[2]);
            int lo = p[0] < p[1] ? (p[0] < p[2] ? p[0] : p[2]) : (p[1] < p[2] ? p[1] : p[2]);
            u32 k = (u32)(hi - lo) + 1; /* los colores vivos pesan más */
            for (int i = 0; i < 3; i++) sum[i] += (uint64_t)p[i] * k;
            weight += k;
        }
    stbi_image_free(pixels);
    u32 rgb[3], top = 1;
    for (int i = 0; i < 3; i++) rgb[i] = (u32)(sum[i] / weight), top = rgb[i] > top ? rgb[i] : top;
    for (int i = 0; i < 3; i++) rgb[i] = rgb[i] * 235 / top;
    c->accent = C2D_Color32(rgb[0], rgb[1], rgb[2], 0xFF);
    C3D_TexFlush(&c->tex);
    C3D_TexSetFilter(&c->tex, GPU_LINEAR, GPU_LINEAR);
    c->loaded = true;
}

void cover_draw(const Cover *c, float x, float y, float size)
{
    if (!c->loaded) {
        round_rect(x, y, size, size, size / 10, c->accent);
        text_center(x + size / 2, y + size * 0.22f, size / 50, C2D_Color32(255, 255, 255, 230), "♪");
        return;
    }
    static const Tex3DS_SubTexture sub = { SIDE, SIDE, 0, 1, 1, 0 };
    C2D_Image image = { (C3D_Tex *)&c->tex, &sub };
    C2D_DrawImageAt(image, x, y, 0.5f, NULL, size / SIDE, size / SIDE);
}
