#ifndef PHASE0_ENGINE_H
#define PHASE0_ENGINE_H
#include <stdint.h>
#include <stddef.h>

typedef struct Engine Engine;

/* Inputs are mono f32le PCM at 16 kHz or int64le Capy phoneme IDs.
 * Results are JSON Lines (STT) or mono f32le PCM at 24 kHz (TTS). */
enum { ENGINE_STT, ENGINE_TTS, ENGINE_STT_STREAM };
/* In-memory calls are synchronous. The sink must consume borrowed bytes before returning 1.
 * Transcription emits the same JSON Lines as the file CLI. Synthesis emits native float PCM. */
typedef int (*EngineWrite)(void *context, const void *data, size_t length);
Engine *engine_new(int mode);
void *engine_stream_new(Engine *engine);
int engine_transcribe(Engine *engine, const float *pcm, size_t count, EngineWrite write, void *context,
                      int64_t *first_output_ns);
int engine_synthesize(Engine *engine, int64_t *ids, size_t count, EngineWrite write, void *context,
                      int64_t *first_output_ns);
Engine *engine_prepare(int mode, const char *input_path, const char *output_path);
int engine_load(Engine *engine, const char *model_path, const char *aux_path);
int engine_run(Engine *engine, int64_t *first_output_ns);
void engine_free(Engine *engine);

#endif
