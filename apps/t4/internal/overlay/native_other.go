//go:build !(darwin && !ios && cgo) && !(linux && !android)

package overlay

import "errors"

func nativeAvailable() bool { return false }

func openEngine() (Engine, error) {
	return nil, errors.New("floating annotations are not available on this device")
}
