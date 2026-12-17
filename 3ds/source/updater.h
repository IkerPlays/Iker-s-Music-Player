#pragma once
#include "app.h"

typedef enum { UPDATE_IDLE, UPDATE_CHECKING, UPDATE_CURRENT, UPDATE_AVAILABLE, UPDATE_DOWNLOADING,
               UPDATE_READY, UPDATE_ERROR } UpdateStatus;

typedef struct {
    UpdateStatus status;
    char version[32];
    bool dev;
    int percent;
} UpdateState;

bool updater_init(const char *selfPath);
void updater_exit(void);
/* Stable: se descarga sola. Devbuild: solo avisa, salvo `download`. */
void updater_check(bool devbuilds, bool download);
UpdateState updater_state(void);
/* Instala lo descargado. Llamar con el hilo parado y romfs cerrado. */
bool updater_install(void (*progress)(int percent));
/* Hay una actualización descargada de una sesión anterior. */
bool updater_pending(void);
