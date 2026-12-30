package main

/*
#include "../native/engine.h"
#include <stdlib.h>
*/
import "C"

import (
	"fmt"
	"os"
	"runtime"
	"strconv"
	"time"
	"unsafe"
)

func run() error {
	args := os.Args
	if len(args) != 7 {
		return fmt.Errorf("usage: %s stt|stt-stream|tts MODEL AUX INPUT OUTPUT REPEATS", args[0])
	}
	repeats, err := strconv.Atoi(args[6])
	if err != nil || repeats < 1 {
		return fmt.Errorf("REPEATS must be a positive integer")
	}

	// Keep the native model and all inference calls on its owning thread.
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var mode C.int
	switch args[1] {
	case "stt":
		mode = C.ENGINE_STT
	case "tts":
		mode = C.ENGINE_TTS
	case "stt-stream":
		mode = C.ENGINE_STT_STREAM
	default:
		return fmt.Errorf("unknown mode %q", args[1])
	}
	paths := make([]*C.char, 4)
	for i := range paths {
		paths[i] = C.CString(args[i+2])
		defer C.free(unsafe.Pointer(paths[i]))
	}

	engine := C.engine_prepare(mode, paths[2], paths[3])
	if engine == nil {
		return fmt.Errorf("input preparation failed")
	}
	defer C.engine_free(engine)
	start := time.Now()
	if C.engine_load(engine, paths[0], paths[1]) == 0 {
		return fmt.Errorf("model loading failed")
	}
	fmt.Printf("load,%d\n", time.Since(start).Nanoseconds())
	for i := 0; i < repeats; i++ {
		var first C.int64_t
		start = time.Now()
		if C.engine_run(engine, &first) == 0 {
			return fmt.Errorf("inference failed")
		}
		elapsed := time.Since(start).Nanoseconds()
		fmt.Printf("infer,%d,%d\n", elapsed, int64(first))
	}
	return nil
}

func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
