// CGo bindings to the TinyASR speech-recognition C ABI
// (github.com/Adelodunpeter25/tinyasr, a fork of dkaraush/tinyasr adding a
// cdylib build). The shared library is loaded at runtime via dlopen from
// TINYASR_LIB_PATH or beside the binary under third_party/tinyasr — the
// build does not need the library, and callers fall back when it is absent.
package tinyasr

/*
#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

typedef void (*tinyasr_task_t)(void *, size_t);
typedef void (*tinyasr_parallel_for_t)(void *, size_t, tinyasr_task_t, void *);
typedef struct tinyasr_models_cmd { char opaque[8]; } tinyasr_models_cmd;
typedef void *(*tinyasr_load_file_t)(const char *, const char *, char *, size_t);
typedef int (*tinyasr_set_para_file_t)(void *, const char *, char *, size_t);
typedef void (*tinyasr_free_t)(void *);
typedef void (*tinyasr_set_threads_t)(void *, uint32_t);
typedef uint32_t (*tinyasr_version_t)(void);
typedef void *(*tinyasr_file_new_t)(const void *, const char *, uint32_t, char *, size_t);
typedef void (*tinyasr_file_push_t)(void *, const float *, size_t);
typedef void (*tinyasr_file_finish_t)(void *);
typedef const char *(*tinyasr_file_next_t)(void *);
typedef void (*tinyasr_file_free_t)(void *);

#ifdef _WIN32
static void *tinyasr_open_library(const char *path) { return (void *)LoadLibraryA(path); }
static void *tinyasr_symbol(void *dl, const char *name) { return (void *)GetProcAddress((HMODULE)dl, name); }
#else
static void *tinyasr_open_library(const char *path) { return dlopen(path, RTLD_NOW|RTLD_LOCAL); }
static void *tinyasr_symbol(void *dl, const char *name) { return dlsym(dl, name); }
#endif

static tinyasr_load_file_t p_load_file;
static tinyasr_set_para_file_t p_set_para_file;
static tinyasr_free_t p_free;
static tinyasr_set_threads_t p_set_threads;
static tinyasr_version_t p_version;
static tinyasr_file_new_t p_file_new;
static tinyasr_file_push_t p_file_push;
static tinyasr_file_finish_t p_file_finish;
static tinyasr_file_next_t p_file_next;
static tinyasr_file_free_t p_file_free;

static bool tinyasr_bind_all(void *dl) {
	p_load_file = (tinyasr_load_file_t)tinyasr_symbol(dl, "tinyasr_load_file");
	if (!p_load_file) return false;
	p_set_para_file = (tinyasr_set_para_file_t)tinyasr_symbol(dl, "tinyasr_set_para_file");
	p_free = (tinyasr_free_t)tinyasr_symbol(dl, "tinyasr_free");
	if (!p_free) return false;
	p_set_threads = (tinyasr_set_threads_t)tinyasr_symbol(dl, "tinyasr_set_threads");
	p_version = (tinyasr_version_t)tinyasr_symbol(dl, "tinyasr_version");
	p_file_new = (tinyasr_file_new_t)tinyasr_symbol(dl, "tinyasr_file_new");
	if (!p_file_new) return false;
	p_file_push = (tinyasr_file_push_t)tinyasr_symbol(dl, "tinyasr_file_push");
	if (!p_file_push) return false;
	p_file_finish = (tinyasr_file_finish_t)tinyasr_symbol(dl, "tinyasr_file_finish");
	if (!p_file_finish) return false;
	p_file_next = (tinyasr_file_next_t)tinyasr_symbol(dl, "tinyasr_file_next");
	if (!p_file_next) return false;
	p_file_free = (tinyasr_file_free_t)tinyasr_symbol(dl, "tinyasr_file_free");
	if (!p_file_free) return false;
	return true;
}

static void *go_load_file(const char *asr, const char *vad, char *err, size_t err_len) {
	return p_load_file(asr, vad, err, err_len);
}
static int go_set_para_file(void *m, const char *path, char *err, size_t err_len) {
	if (!p_set_para_file) return 0;
	return p_set_para_file(m, path, err, err_len);
}
static void go_free(void *m) { p_free(m); }
static void go_set_threads(void *m, uint32_t n) { if (p_set_threads) p_set_threads(m, n); }
static uint32_t go_version(void) { return p_version ? p_version() : 0; }
static void *go_file_new(const void *m, const char *lang, uint32_t beam, char *err, size_t err_len) {
	return p_file_new(m, lang, beam, err, err_len);
}
static void go_file_push(void *f, const float *pcm, size_t n) { p_file_push(f, pcm, n); }
static void go_file_finish(void *f) { p_file_finish(f); }
static const char *go_file_next(void *f) { return p_file_next(f); }
static void go_file_free(void *f) { p_file_free(f); }
*/
import "C"

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"unsafe"
)

var (
	loadOnce sync.Once
	bound    bool
	loadErr  error
)

// Load resolves the TinyASR shared library at runtime. Search paths:
// TINYASR_LIB_PATH env, libtinyasr.{so,dylib,dll} beside the binary and
// under third_party/tinyasr, then /usr/local/lib. Mirrors the fff loader.
func Load() error {
	loadOnce.Do(func() {
		names := []string{"libtinyasr.so", "libtinyasr.dylib"}
		if runtime.GOOS == "windows" {
			names = []string{"libtinyasr.dll"}
		}
		candidates := []string{}
		if p := os.Getenv("TINYASR_LIB_PATH"); p != "" {
			candidates = append(candidates, p)
		}
		if exe, err := os.Executable(); err == nil {
			exeDir := filepath.Dir(exe)
			for _, n := range names {
				candidates = append(candidates,
					filepath.Join(exeDir, n),
					filepath.Join(exeDir, "third_party", "tinyasr", n),
				)
			}
		}
		for _, n := range names {
			candidates = append(candidates,
				filepath.Join("third_party", "tinyasr", n),
				filepath.Join("apps", "server-go", "third_party", "tinyasr", n),
				filepath.Join("/usr/local/lib", n),
			)
		}
		if _, src, _, ok := runtime.Caller(0); ok {
			moduleDir := filepath.Join(filepath.Dir(src), "..", "..")
			for _, n := range names {
				candidates = append(candidates, filepath.Join(moduleDir, "third_party", "tinyasr", n))
			}
		}
		var handle unsafe.Pointer
		for _, path := range candidates {
			if _, err := os.Stat(path); err != nil {
				continue
			}
			if abs, err := filepath.Abs(path); err == nil {
				path = abs
			}
			cpath := C.CString(path)
			h := C.tinyasr_open_library(cpath)
			C.free(unsafe.Pointer(cpath))
			if h != nil {
				handle = h
				break
			}
		}
		if handle == nil {
			loadErr = fmt.Errorf("tinyasr library not found (set TINYASR_LIB_PATH)")
			return
		}
		if !bool(C.tinyasr_bind_all(handle)) {
			loadErr = fmt.Errorf("tinyasr library missing required symbols")
			return
		}
		bound = true
	})
	return loadErr
}

// Available reports whether the library loaded successfully.
func Available() bool { return Load() == nil }

// Version is the library API version (0 when unavailable).
func Version() uint32 {
	if Load() != nil {
		return 0
	}
	return uint32(C.go_version())
}

// Models is a loaded recognizer plus its VAD. One instance serves
// concurrent file transcriptions; each call runs on the caller thread.
type Models struct {
	handle unsafe.Pointer
}

// LoadModels loads the ASR model and VAD from disk paths, read directly
// by the library (std build streams the model one tensor at a time).
func LoadModels(asrPath, vadPath string) (*Models, error) {
	if err := Load(); err != nil {
		return nil, err
	}
	errn := make([]byte, 512)
	asrC := C.CString(asrPath)
	defer C.free(unsafe.Pointer(asrC))
	vadC := C.CString(vadPath)
	defer C.free(unsafe.Pointer(vadC))
	h := C.go_load_file(asrC, vadC, (*C.char)(unsafe.Pointer(&errn[0])), C.size_t(len(errn)))
	if h == nil {
		return nil, fmt.Errorf("tinyasr model load failed: %s", cErrString(errn))
	}
	return &Models{handle: h}, nil
}

// SetParaFile attaches the optional paragraph model. Failure disables
// paragraphing only; the recognizer stays usable.
func (m *Models) SetParaFile(path string) {
	if m == nil || m.handle == nil || path == "" {
		return
	}
	errn := make([]byte, 512)
	p := C.CString(path)
	defer C.free(unsafe.Pointer(p))
	C.go_set_para_file(m.handle, p, (*C.char)(unsafe.Pointer(&errn[0])), C.size_t(len(errn)))
}

// SetThreads splits the bigger steps over n threads. Call right after
// LoadModels, before any transcription runs on the instance.
func (m *Models) SetThreads(n uint32) {
	if m == nil || m.handle == nil {
		return
	}
	C.go_set_threads(m.handle, C.uint32_t(n))
}

// Close releases the loaded models.
func (m *Models) Close() {
	if m == nil || m.handle == nil {
		return
	}
	C.go_free(m.handle)
	m.handle = nil
}

// FileTranscriber is one in-flight file transcription. Not safe for
// concurrent use; each Transcribe call makes its own.
type FileTranscriber struct {
	handle unsafe.Pointer
}

// NewFile starts a transcription for exactly one language. beam 0 uses
// the library default (4); beam 1 is greedy and fastest.
func (m *Models) NewFile(lang string, beam uint32) (*FileTranscriber, error) {
	if m == nil || m.handle == nil {
		return nil, errors.New("tinyasr models not loaded")
	}
	errn := make([]byte, 512)
	langC := C.CString(lang)
	defer C.free(unsafe.Pointer(langC))
	h := C.go_file_new(m.handle, langC, C.uint32_t(beam), (*C.char)(unsafe.Pointer(&errn[0])), C.size_t(len(errn)))
	if h == nil {
		return nil, fmt.Errorf("tinyasr new transcription failed for %q: %s", lang, cErrString(errn))
	}
	return &FileTranscriber{handle: h}, nil
}

// Push feeds mono 16 kHz float samples in [-1, 1].
func (f *FileTranscriber) Push(pcm []float32) {
	if f == nil || f.handle == nil || len(pcm) == 0 {
		return
	}
	C.go_file_push(f.handle, (*C.float)(unsafe.Pointer(&pcm[0])), C.size_t(len(pcm)))
}

// Finish marks the end of the audio; drain Next until it returns "".
func (f *FileTranscriber) Finish() {
	if f == nil || f.handle == nil {
		return
	}
	C.go_file_finish(f.handle)
}

// Next returns the next piece of UTF-8 JSON, or "" when more audio is
// needed (before Finish) or none remains (after Finish).
func (f *FileTranscriber) Next() string {
	if f == nil || f.handle == nil {
		return ""
	}
	s := C.go_file_next(f.handle)
	if s == nil {
		return ""
	}
	return C.GoString(s)
}

// Close releases the transcription.
func (f *FileTranscriber) Close() {
	if f == nil || f.handle == nil {
		return
	}
	C.go_file_free(f.handle)
	f.handle = nil
}

func cErrString(buf []byte) string {
	for i, b := range buf {
		if b == 0 {
			return strings.TrimSpace(string(buf[:i]))
		}
	}
	return strings.TrimSpace(string(buf))
}
