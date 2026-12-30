#ifndef PHASE0_ENGINE_H
#define PHASE0_ENGINE_H
#include <stdint.h>

typedef struct Engine Engine;

/* Inputs are mono f32le PCM at 16 kHz or int64le Capy phoneme IDs.
 * Results are JSON Lines (STT) or mono f32le PCM at 24 kHz (TTS). */
enum { ENGINE_STT, ENGINE_TTS, ENGINE_STT_STREAM };
Engine *engine_prepare(int mode, const char *input_path, const char *output_path);
int engine_load(Engine *engine, const char *model_path, const char *aux_path);
int engine_run(Engine *engine, int64_t *first_output_ns);
void engine_free(Engine *engine);

#endif
