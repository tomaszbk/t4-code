//go:build !(linux && !android && cgo && !purego)

package platform

import "unsafe"

const UseLinuxFrameless = false

func ApplyLinuxFrameless(unsafe.Pointer) {}
