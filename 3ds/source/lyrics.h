#pragma once
#include "app.h"
#include "core.h"

typedef enum { LYRICS_NONE, LYRICS_SEARCHING, LYRICS_SYNCED, LYRICS_PLAIN, LYRICS_INSTRUMENTAL, LYRICS_MISSING } LyricsStatus;

typedef struct {
    LyricsStatus status;
    uint32_t serial; /* de la canción para la que es */
    Lrc lrc;         /* LYRICS_SYNCED o LYRICS_PLAIN (tiempos a 0) */
    bool cut;        /* nuestra versión es más corta que la encontrada */
} Lyrics;

bool lyrics_init(void);
void lyrics_exit(void);
/* Busca en segundo plano; `online` permite usar internet. */
void lyrics_request(uint32_t serial, const char *path, const char *title, const char *artist,
                    int duration_ms, bool online, bool refresh);
/* true si hay resultado nuevo; `out` pasa a ser del que llama. */
bool lyrics_take(Lyrics *out);
