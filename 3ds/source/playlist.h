/* Playlists de la consola: nombre y lista de rutas, guardadas en un archivo de texto. Sin nada de la consola. */
#pragma once
#include <stdbool.h>

#define PL_MAX 24
#define PL_MAX_SONGS 1000
#define PL_NAME 48

typedef struct {
    char name[PL_NAME];
    char **paths;
    int count;
} Playlist;

extern Playlist g_playlists[PL_MAX];
extern int g_playlistCount;

void pl_clear(void);
/* Índice de la playlist nueva, o -1 si el nombre está vacío, repetido o ya hay demasiadas. */
int pl_create(const char *name);
int pl_find(const char *name);
/* Añade al final; false si ya estaba, está llena o no hay memoria. */
bool pl_add(int pl, const char *path);
void pl_remove_song(int pl, int position);
void pl_delete(int pl);
bool pl_has(int pl, const char *path);
bool pl_load(const char *file);
bool pl_save(const char *file);
/* Texto de una playlist, para pruebas y para guardar (free). */
char *pl_format(void);
void pl_parse(const char *text);
