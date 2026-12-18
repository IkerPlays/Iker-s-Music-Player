/* Lógica sin nada propio de la consola (se prueba también en el PC). */
#pragma once
#include <stdbool.h>
#include <stddef.h>

typedef struct {
    int ms;
    char *text;
} LrcLine;

typedef struct {
    LrcLine *lines;
    int count;
} Lrc;

typedef struct {
    char title[128];
    char artist[96];
} Query;

#define MAX_QUERIES 12

bool lrc_parse(const char *text, Lrc *out);
void lrc_free(Lrc *lrc);
/* Línea que suena en `ms`, o -1. */
int lrc_active(const Lrc *lrc, int ms);

void text_normalize(const char *in, char *out, size_t size);
/* Parecido 0..1 entre dos títulos o artistas. */
float text_similarity(const char *a, const char *b);
/* Formas de buscar una canción a partir de etiquetas y nombre de archivo. */
int text_queries(const char *title, const char *artist, const char *filename, Query out[MAX_QUERIES]);
/* Puntuación de un resultado; por debajo de SCORE_ACCEPT no vale. */
float text_score(const Query *q, const char *title, const char *artist, double ours, double theirs);
#define SCORE_ACCEPT 0.66f

bool version_newer(const char *candidate, const char *current);
