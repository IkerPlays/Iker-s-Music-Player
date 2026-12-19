#pragma once
#include "app.h"

typedef struct {
    char *path;
    char title[128];
    char artist[96];
    bool favorite;
    bool tagged; /* etiquetas ya leídas */
} Song;

typedef struct {
    char music[PATH_LEN];
    bool devbuilds, autoLyrics, shuffle;
    int repeat; /* 0 no, 1 todas, 2 una */
    int eq;     /* preajuste */
} Config;

extern Config g_config;
extern Song *g_songs;
extern int g_songCount;

void config_load(void);
void config_save(void);
void library_scan(void);
void library_free(void);
/* Añade un archivo recién llegado sin volver a leer la carpeta (no corta la música). Devuelve su índice o -1. */
int library_add(const char *path);
int library_find(const char *path);
/* Lee título y artista la primera vez que hacen falta. */
void library_tags(int index);
void favorites_save(void);
/* Desfase de letra guardado para una canción, en ms. */
int offset_load(const char *path);
void offset_save(const char *path, int ms);
uint32_t path_hash(const char *path);
/* Carátula incrustada o de la carpeta: bytes del JPG/PNG (free) o NULL. */
uint8_t *cover_load(const char *path, size_t *size);
