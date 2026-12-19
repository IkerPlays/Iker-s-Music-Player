/* Cliente del servidor de descargas (la API de Netlify): buscar en Spotify y bajar canciones o playlists. */
#pragma once
#include "app.h"
#include "dlcore.h"

typedef struct {
    bool busy;
    bool online; /* la última comprobación del servidor dijo «encendido» */
    char status[160];
    int percent; /* -1 si no hay barra */
    int queued;  /* canciones esperando su turno */
    int resultCount;
    DlTrack results[DL_MAX_RESULTS];
    uint32_t resultsSerial; /* sube con cada búsqueda nueva */
    uint32_t filesSerial;   /* sube cuando llega un archivo nuevo */
} DlState;

void dl_init(void);
void dl_exit(void);
bool dl_configured(void);
const char *dl_url(void);
bool dl_has_key(void);
bool dl_set_url(const char *url);
void dl_set_key(const char *key);

void dl_search(const char *query);
/* Mete la canción en la cola: se bajan de una en una. */
bool dl_queue_track(const DlTrack *track);
/* Playlist, álbum o canción pegados como enlace. Se baja canción a canción y se crea una playlist. */
void dl_get_link(const char *link);
void dl_check_server(void);
void dl_cancel(void);
DlState dl_state(void);
/* Archivos que han llegado desde la última vez (cada ruta con free, y la lista también). Devuelve cuántos. */
int dl_take_files(char ***paths);
/* Si hay una playlist recién descargada: su nombre y rutas (con free). */
bool dl_take_playlist(char *name, size_t size, char ***paths, int *count);
