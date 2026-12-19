#pragma once
#include "app.h"

bool net_init(void);
void net_exit(void);
/* Hace que las transferencias en curso se corten (al salir). */
void net_stop(void);
/* GET a memoria (free). NULL si falla. */
char *net_get(const char *url);
bool net_download(const char *url, const char *path, void (*progress)(int percent));
void net_escape(const char *in, char *out, size_t size);
/* Llamada a la API de descargas (Authorization: Bearer). Devuelve el cuerpo (free) aunque el estado sea de error;
 * NULL solo si no hubo conexión. `status` recibe el código HTTP (0 sin conexión). */
char *net_api(const char *method, const char *url, const char *key, const char *body, long *status);
/* Baja un archivo de la API; borra el resultado si el estado no es 200. */
bool net_download_api(const char *url, const char *key, const char *path, void (*progress)(int), long *status);
