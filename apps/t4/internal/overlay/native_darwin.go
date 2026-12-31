//go:build darwin && !ios && cgo

package overlay

/*
#cgo CFLAGS: -fobjc-arc -Wall
#cgo LDFLAGS: -framework AppKit -framework AVFoundation -framework ScreenCaptureKit -framework CoreMedia -framework CoreVideo -framework CoreGraphics -framework CoreAudio -framework ImageIO -framework ApplicationServices
#include "voz_darwin.h"
*/
import "C"

import (
	"errors"
	"unsafe"
)

// darwinEngine talks to voz_darwin.m in this process. AppKit allows one session.
type darwinEngine struct{ buf []byte }

func nativeAvailable() bool { return C.t4_mac_voz_disponible() != 0 }

func openEngine() (Engine, error) {
	if !nativeAvailable() {
		return nil, errors.New("floating annotations need macOS 14.2 or later")
	}
	return &darwinEngine{buf: make([]byte, maxEngineMessage)}, nil
}

func (e *darwinEngine) Send(command []byte) error {
	if len(command) == 0 || C.t4_mac_voz_orden((*C.uint8_t)(unsafe.Pointer(&command[0])), C.uint64_t(len(command))) == 0 {
		return errors.New("could not reach the annotation bar")
	}
	return nil
}

func (e *darwinEngine) Next() ([]byte, error) {
	n := C.t4_mac_voz_evento((*C.uint8_t)(unsafe.Pointer(&e.buf[0])), C.uint64_t(len(e.buf)))
	if n == 0 {
		return nil, nil
	}
	return e.buf[:n], nil
}

func (e *darwinEngine) Close() {}
