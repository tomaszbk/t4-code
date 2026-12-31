//go:build !(linux && !android && cgo && !gtk3 && !purego)

package platform

import "unsafe"

const UseLinuxFrameless = false

func ApplyLinuxFrameless(unsafe.Pointer) {}
