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
