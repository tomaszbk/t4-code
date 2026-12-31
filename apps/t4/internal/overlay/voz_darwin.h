// C ABI between Go and the native annotation session.
#pragma once
#include <stdint.h>

/// Whether this macOS has every ScreenCaptureKit API the session needs (14.2).
int32_t t4_mac_voz_disponible(void);

/// Queues one JSON command on the main thread and returns at once. The bytes are copied.
/// Called on main, it runs before returning. Returns 0 only for malformed JSON; every
/// later failure arrives as an "error" or "fatal" event.
int32_t t4_mac_voz_orden(const uint8_t *json, uint64_t n);

/// Takes the next JSON event. Returns its size, or 0 when there is none. Any thread.
uint64_t t4_mac_voz_evento(uint8_t *out, uint64_t cap);
