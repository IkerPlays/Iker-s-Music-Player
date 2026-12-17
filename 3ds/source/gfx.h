#pragma once
#include "app.h"
#include <citro2d.h>

typedef struct {
    C3D_Tex tex;
    bool loaded;
    u32 accent;
} Cover;

bool gfx_init(void);
void gfx_exit(void);
void gfx_frame(void); /* antes de dibujar texto */

void text_draw(float x, float y, float scale, u32 color, const char *s);
void text_center(float cx, float y, float scale, u32 color, const char *s);
/* Recorta con "..." para que quepa en `width`. */
void text_clip(float x, float y, float scale, u32 color, float width, const char *s);
float text_width(float scale, const char *s);
/* Parte `s` en renglones de como mucho `width`; devuelve cuántos. */
int text_wrap(const char *s, float scale, float width, char lines[][128], int max);

void round_rect(float x, float y, float w, float h, float r, u32 color);

void cover_set(Cover *c, const uint8_t *image, size_t size);
void cover_draw(const Cover *c, float x, float y, float size);
