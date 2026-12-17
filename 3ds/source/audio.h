#pragma once
#include "app.h"

#define BARS 24
#define EQ_PRESETS 5

extern const char *const EQ_NAMES[EQ_PRESETS];

bool audio_init(void);
void audio_exit(void);
/* Carga y reproduce; el resultado se ve en audio_state(). */
void audio_play(const char *path);
void audio_stop(void);
void audio_pause(bool paused);
void audio_seek(int ms);
void audio_volume(float volume);
void audio_eq(int preset);

typedef struct {
    bool loaded, paused, finished, failed;
    int position, duration; /* ms */
    uint32_t serial;        /* cambia con cada audio_play */
} AudioState;

AudioState audio_state(void);
void audio_levels(float out[BARS]);
