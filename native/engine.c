#ifndef _WIN32
#define _POSIX_C_SOURCE 200809L
#endif
#include "engine.h"
#include "onnxruntime_c_api.h"
#include "tinyasr.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <errno.h>
#endif

enum { STATE_COUNT = 9, INPUT_COUNT = 12, OUTPUT_COUNT = 10 };
static const char *const inputs[INPUT_COUNT] = {
    "phoneme_chunk", "voice_vec", "commit_len", "enc_kv", "dec_kv",
    "enc_pos", "dec_pos", "stem_buf", "conv_buf", "phase_state", "ola_tail", "noise_pos"
};
static const char *const outputs[OUTPUT_COUNT] = {
    "audio_chunk", "new_enc_kv", "new_dec_kv", "new_enc_pos", "new_dec_pos",
    "new_stem_buf", "new_conv_buf", "new_phase_state", "new_ola_tail", "new_noise_pos"
};

struct Engine {
    int mode;
    void *input;
    size_t count;
    char *output_path;
    tinyasr_models *asr;
    const OrtApi *ort;
    OrtEnv *env;
    OrtSession *session;
    OrtMemoryInfo *memory;
    float voice[224];
};

static int64_t now_ns(void) {
#ifdef _WIN32
    LARGE_INTEGER stamp, frequency;
    QueryPerformanceCounter(&stamp);
    QueryPerformanceFrequency(&frequency);
    return (int64_t)((double)stamp.QuadPart / (double)frequency.QuadPart * 1e9);
#else
    struct timespec stamp;
    clock_gettime(CLOCK_MONOTONIC, &stamp);
    return (int64_t)stamp.tv_sec * 1000000000 + stamp.tv_nsec;
#endif
}

static void wait_until(int64_t deadline) {
    for (int64_t remaining = deadline - now_ns(); remaining > 0; remaining = deadline - now_ns()) {
#ifdef _WIN32
        Sleep((DWORD)((remaining + 999999) / 1000000));
#else
        struct timespec delay = {remaining / 1000000000, remaining % 1000000000};
        if (nanosleep(&delay, NULL) != 0 && errno != EINTR) break;
#endif
    }
}

#ifdef _WIN32
static wchar_t *utf8_path(const char *path) {
    int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, NULL, 0);
    if (!length) return NULL;
    wchar_t *wide = malloc((size_t)length * sizeof(*wide));
    if (wide && !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, wide, length)) {
        free(wide);
        return NULL;
    }
    return wide;
}
#endif

static FILE *open_path(const char *path, int write) {
#ifdef _WIN32
    wchar_t *wide = utf8_path(path);
    FILE *file = wide ? _wfopen(wide, write ? L"wb" : L"rb") : NULL;
    free(wide);
    return file;
#else
    return fopen(path, write ? "wb" : "rb");
#endif
}

static void *read_file(const char *path, size_t element_size, size_t *count) {
    FILE *file = open_path(path, 0);
    void *data = NULL;
    if (!file) {
        perror(path);
        return NULL;
    }
    if (fseek(file, 0, SEEK_END) != 0) goto done;
    long size = ftell(file);
    if (size <= 0 || (size_t)size % element_size != 0) goto done;
    rewind(file);
    data = malloc((size_t)size);
    if (data && fread(data, 1, (size_t)size, file) == (size_t)size) {
        *count = (size_t)size / element_size;
    } else {
        free(data);
        data = NULL;
    }
done:
    fclose(file);
    if (!data) fprintf(stderr, "Cannot read %s as fixed-width input\n", path);
    return data;
}

Engine *engine_new(int mode) {
    Engine *engine = calloc(1, sizeof(*engine));
    if (!engine) return NULL;
    engine->mode = mode;
    return engine;
}

Engine *engine_prepare(int mode, const char *input_path, const char *output_path) {
    Engine *engine = engine_new(mode);
    if (!engine) return NULL;
    engine->input = read_file(input_path, mode == ENGINE_TTS ? sizeof(int64_t) : sizeof(float), &engine->count);
    size_t path_size = strlen(output_path) + 1;
    engine->output_path = malloc(path_size);
    if (engine->output_path) memcpy(engine->output_path, output_path, path_size);
    if (!engine->input || !engine->output_path) {
        engine_free(engine);
        return NULL;
    }
    return engine;
}

static int ort_ok(const OrtApi *ort, OrtStatus *status) {
    if (!status) return 1;
    fprintf(stderr, "ONNX Runtime: %s\n", ort->GetErrorMessage(status));
    ort->ReleaseStatus(status);
    return 0;
}

#define ORT(call) do { if (!ort_ok(ort, ort->call)) goto done; } while (0)

static int load_tts(Engine *engine, const char *model_path, const char *voice_path) {
    size_t count = 0;
    float *voice = read_file(voice_path, sizeof(float), &count);
    int valid = voice && count == sizeof(engine->voice) / sizeof(float);
    if (valid) memcpy(engine->voice, voice, sizeof(engine->voice));
    free(voice);
    if (!valid) {
        fprintf(stderr, "Capy requires a 224-float voice vector\n");
        return 0;
    }

    const OrtApi *ort = OrtGetApiBase()->GetApi(ORT_API_VERSION);
    if (!ort) return 0;
    engine->ort = ort;
    OrtSessionOptions *options = NULL;
    int success = 0;
    ORT(CreateEnv(ORT_LOGGING_LEVEL_WARNING, "phase0", &engine->env));
    ORT(CreateSessionOptions(&options));
    ORT(SetIntraOpNumThreads(options, 1));
    ORT(SetInterOpNumThreads(options, 1));
    ORT(SetSessionExecutionMode(options, ORT_SEQUENTIAL));
    ORT(SetSessionGraphOptimizationLevel(options, ORT_ENABLE_ALL));
#ifdef _WIN32
    wchar_t *wide_model_path = utf8_path(model_path);
    if (!wide_model_path) {
        fprintf(stderr, "Cannot convert model path to UTF-16\n");
        goto done;
    }
    OrtStatus *status = ort->CreateSession(engine->env, wide_model_path, options, &engine->session);
    free(wide_model_path);
    if (!ort_ok(ort, status)) goto done;
#else
    ORT(CreateSession(engine->env, model_path, options, &engine->session));
#endif
    ORT(CreateCpuMemoryInfo(OrtArenaAllocator, OrtMemTypeDefault, &engine->memory));
    success = 1;
done:
    if (options) ort->ReleaseSessionOptions(options);
    return success;
}

int engine_load(Engine *engine, const char *model_path, const char *aux_path) {
    if (engine->mode == ENGINE_TTS) return load_tts(engine, model_path, aux_path);
    char error[512] = {0};
    engine->asr = tinyasr_load_file(model_path, aux_path, error, sizeof(error));
    if (!engine->asr) {
        fprintf(stderr, "tinyasr: %s\n", error);
        return 0;
    }
    tinyasr_set_threads(engine->asr, engine->mode == ENGINE_STT_STREAM ? 2 : 1);
    return 1;
}

static int write_event(FILE *file, const char *event, int64_t start, int64_t *first) {
    if (!event || !*event || strcmp(event, "[]") == 0) return 1;
    if (*first < 0 && strstr(event, "\"text\":")) *first = now_ns() - start;
    return fprintf(file, "%s\n", event) >= 0;
}

void *engine_stream_new(Engine *engine) {
    char error[512] = {0};
    return tinyasr_session_new(engine->asr, "th", NULL, 4, 1, error, sizeof(error));
}

static int run_stt_stream(Engine *engine, FILE *file, int64_t *first) {
    char error[512] = {0};
    int64_t start = now_ns();
    /* Use the upstream low-CPU schedule for live refreshes, with beam 4 for final text. */
    tinyasr_session *session = tinyasr_session_new(engine->asr, "th", NULL, 4, 1,
                                                   error, sizeof(error));
    if (!session) {
        fprintf(stderr, "tinyasr: %s\n", error);
        return 0;
    }
    const char *pace_value = getenv("VOICE_VALIDATION_PACED");
    int paced = pace_value && strcmp(pace_value, "1") == 0;
    int64_t capture_start = now_ns();
    int64_t max_lag = 0;
    int64_t chunk_completion = 0;
    const float *pcm = engine->input;
    int success = 1;
    for (size_t pos = 0; pos < engine->count && success; pos += 1600) {
        size_t count = engine->count - pos;
        if (count > 1600) count = 1600;
        if (paced) {
            /* A microphone can only deliver a block after its final sample. */
            int64_t deadline = capture_start + (int64_t)(pos + count) * 62500;
            wait_until(deadline);
            int64_t lag = now_ns() - deadline;
            if (lag > max_lag) max_lag = lag;
        }
        success = write_event(file, tinyasr_session_push(session, pcm + pos, count), start, first);
    }
    if (paced) chunk_completion = now_ns() - capture_start;
    if (success) success = write_event(file, tinyasr_session_finish(session), start, first);
    if (paced) {
        printf("pace,%lld,%lld,%lld\n", (long long)max_lag, (long long)chunk_completion,
               (long long)(now_ns() - capture_start));
    }
    tinyasr_session_free(session);
    return success;
}

static int drain_stt(tinyasr_file *file, EngineWrite write, void *context, int64_t start, int64_t *first) {
    const char *words;
    while ((words = tinyasr_file_next(file))) {
        if (!*words || strcmp(words, "[]") == 0) continue;
        if (*first < 0 && strstr(words, "\"text\":")) *first = now_ns() - start;
        if (!write(context, words, strlen(words)) || !write(context, "\n", 1)) return 0;
    }
    return 1;
}

int engine_transcribe(Engine *engine, const float *pcm, size_t samples,
                      EngineWrite write, void *context, int64_t *first) {
    *first = -1;
    char error[512] = {0};
    int64_t start = now_ns();
    tinyasr_file *file = tinyasr_file_new(engine->asr, "th", 4, error, sizeof(error));
    if (!file) {
        fprintf(stderr, "tinyasr: %s\n", error);
        return 0;
    }
    int success = 1;
    for (size_t pos = 0; pos < samples && success; pos += 1600) {
        size_t count = samples - pos;
        if (count > 1600) count = 1600;
        tinyasr_file_push(file, pcm + pos, count);
        success = drain_stt(file, write, context, start, first);
    }
    if (success) {
        tinyasr_file_finish(file);
        success = drain_stt(file, write, context, start, first);
    }
    tinyasr_file_free(file);
    return success;
}

static int zero_state(Engine *engine, size_t index, OrtValue **state) {
    const OrtApi *ort = engine->ort;
    OrtTypeInfo *info = NULL;
    const OrtTensorTypeAndShapeInfo *tensor = NULL;
    OrtTensorTypeAndShapeInfo *allocated_shape = NULL;
    ONNXTensorElementDataType element_type;
    OrtAllocator *allocator = NULL;
    size_t rank, count;
    int64_t shape[8];
    void *data = NULL;
    int success = 0;

    ORT(SessionGetInputTypeInfo(engine->session, index, &info));
    ORT(CastTypeInfoToTensorInfo(info, &tensor));
    if (!tensor) goto done;
    ORT(GetTensorElementType(tensor, &element_type));
    ORT(GetDimensionsCount(tensor, &rank));
    if (rank > sizeof(shape) / sizeof(*shape)) goto done;
    ORT(GetDimensions(tensor, shape, rank));
    for (size_t dim = 0; dim < rank; dim++) {
        if (shape[dim] < 0) shape[dim] = 1;
    }
    size_t element_size;
    switch (element_type) {
    case ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT: element_size = sizeof(float); break;
    case ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64: element_size = sizeof(int64_t); break;
    default: goto done;
    }
    ORT(GetAllocatorWithDefaultOptions(&allocator));
    ORT(CreateTensorAsOrtValue(allocator, shape, rank, element_type, state));
    ORT(GetTensorTypeAndShape(*state, &allocated_shape));
    ORT(GetTensorShapeElementCount(allocated_shape, &count));
    if (count > SIZE_MAX / element_size) goto done;
    ORT(GetTensorMutableData(*state, &data));
    if (count) memset(data, 0, count * element_size);
    success = 1;
done:
    if (allocated_shape) ort->ReleaseTensorTypeAndShapeInfo(allocated_shape);
    if (info) ort->ReleaseTypeInfo(info);
    if (!success) fprintf(stderr, "Cannot initialize Capy state %s\n", inputs[index]);
    return success;
}

static int tts_step(Engine *engine, int64_t *ids, size_t window, int64_t commit,
                    EngineWrite write, void *context, int64_t *first, int64_t start,
                    OrtValue *values[INPUT_COUNT]) {
    const OrtApi *ort = engine->ort;
    OrtValue *result[OUTPUT_COUNT] = {0};
    OrtTensorTypeAndShapeInfo *audio_info = NULL;
    const size_t lookahead = 8;
    if (window > (size_t)commit + lookahead) window = (size_t)commit + lookahead;
    int64_t ids_shape[] = {1, (int64_t)window};
    int64_t scalar_shape[] = {1};
    int success = 0;

    ORT(CreateTensorWithDataAsOrtValue(engine->memory, ids,
        window * sizeof(int64_t), ids_shape, 2, ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64, &values[0]));
    ORT(CreateTensorWithDataAsOrtValue(engine->memory, &commit, sizeof(commit), scalar_shape, 1,
        ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64, &values[2]));
    ORT(Run(engine->session, NULL, inputs, (const OrtValue *const *)values, INPUT_COUNT,
        outputs, OUTPUT_COUNT, result));

    void *audio = NULL;
    size_t count;
    ORT(GetTensorTypeAndShape(result[0], &audio_info));
    ORT(GetTensorShapeElementCount(audio_info, &count));
    ORT(GetTensorMutableData(result[0], &audio));
    if (count > 0 && *first < 0) *first = now_ns() - start;
    if (count > SIZE_MAX / sizeof(float) ||
        (count > 0 && !write(context, audio, count * sizeof(float)))) goto done;
    for (size_t i = 0; i < STATE_COUNT; i++) {
        ort->ReleaseValue(values[3 + i]);
        values[3 + i] = result[1 + i];
        result[1 + i] = NULL;
    }
    success = 1;
done:
    if (audio_info) ort->ReleaseTensorTypeAndShapeInfo(audio_info);
    for (size_t i = 0; i < OUTPUT_COUNT; i++) {
        if (result[i]) ort->ReleaseValue(result[i]);
    }
    for (size_t i = 0; i <= 2; i += 2) {
        if (values[i]) ort->ReleaseValue(values[i]);
        values[i] = NULL;
    }
    return success;
}

int engine_synthesize(Engine *engine, int64_t *ids, size_t count,
                      EngineWrite write, void *context, int64_t *first) {
    *first = -1;
    int64_t start = now_ns();
    const OrtApi *ort = engine->ort;
    OrtValue *values[INPUT_COUNT] = {0};
    int64_t voice_shape[] = {1, 224};
    int success = 0;
    ORT(CreateTensorWithDataAsOrtValue(engine->memory, engine->voice, sizeof(engine->voice),
        voice_shape, 2, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &values[1]));
    for (size_t i = 3; i < INPUT_COUNT; i++) {
        if (!zero_state(engine, i, &values[i])) goto done;
    }
    for (size_t pos = 0, chunk = 36; pos < count; chunk += 8) {
        size_t commit = count - pos;
        if (commit > chunk) commit = chunk;
        if (!tts_step(engine, ids + pos, count - pos, (int64_t)commit,
                      write, context, first, start, values)) goto done;
        pos += commit;
    }
    success = *first >= 0;
done:
    for (size_t i = 0; i < INPUT_COUNT; i++) {
        if (values[i]) ort->ReleaseValue(values[i]);
    }
    return success;
}

static int file_write(void *context, const void *data, size_t length) {
    return fwrite(data, 1, length, context) == length;
}

int engine_run(Engine *engine, int64_t *first_output_ns) {
    *first_output_ns = -1;
    FILE *file = open_path(engine->output_path, 1);
    if (!file) {
        perror(engine->output_path);
        return 0;
    }
    int success;
    switch (engine->mode) {
    case ENGINE_TTS:
        success = engine_synthesize(engine, engine->input, engine->count, file_write, file, first_output_ns);
        break;
    case ENGINE_STT_STREAM: success = run_stt_stream(engine, file, first_output_ns); break;
    default:
        success = engine_transcribe(engine, engine->input, engine->count, file_write, file, first_output_ns);
        break;
    }
    if (fclose(file) != 0) {
        perror(engine->output_path);
        success = 0;
    }
    return success;
}

void engine_free(Engine *engine) {
    if (engine->asr) tinyasr_free(engine->asr);
    if (engine->memory) engine->ort->ReleaseMemoryInfo(engine->memory);
    if (engine->session) engine->ort->ReleaseSession(engine->session);
    if (engine->env) engine->ort->ReleaseEnv(engine->env);
    free(engine->input);
    free(engine->output_path);
    free(engine);
}
