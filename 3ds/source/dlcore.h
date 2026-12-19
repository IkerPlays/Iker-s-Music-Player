/* Lógica del cliente de descargas sin nada propio de la consola (se prueba también en el PC). */
#pragma once
#include <stdbool.h>
#include <stddef.h>

#define DL_MAX_RESULTS 15

typedef struct {
    char id[32];
    char title[128];
    char artist[96];
    char album[96];
    int seconds;
    char url[96];
} DlTrack;

typedef enum { DLJ_NONE, DLJ_QUEUED, DLJ_PROCESSING, DLJ_COMPLETED, DLJ_FAILED, DLJ_CANCELLED } DlJobStatus;

typedef struct {
    char id[24];
    DlJobStatus status;
    int progress, total, processed, fileCount;
    char name[128];
    char error[160];
} DlJob;

/* {"results":[...]} de /api/search/spotify. Devuelve cuántas canciones válidas leyó. */
int dl_parse_search(const char *json, DlTrack *out, int max);
/* Trabajo (respuesta de crear o consultar). */
bool dl_parse_job(const char *json, DlJob *out);
/* Nombre (con subcarpetas) y tamaño del archivo `index` de un trabajo. */
bool dl_job_file(const char *json, int index, char *name, size_t size, long *bytes);
/* Dirección de Netlify: https obligatorio, sin barra final ni ruta. */
bool dl_base_url(const char *in, char *out, size_t size);
/* Nombre de archivo válido en FAT (la tarjeta SD de la consola). */
void dl_safe_name(const char *in, char *out, size_t size);
/* Ruta relativa segura (sin «..», sin raíz). Devuelve false si no vale. */
bool dl_safe_rel(const char *in, char *out, size_t size);
/* El servidor está apagado según la respuesta de la API. */
bool dl_is_offline(long status, const char *body);
/* Enlace pegado a mano: lo deja limpio. `spotify` dice de dónde es. */
bool dl_detect_link(const char *in, char *out, size_t size, bool *spotify);
/* Texto de un fallo HTTP para mostrar en pantalla. */
const char *dl_http_message(long status);
