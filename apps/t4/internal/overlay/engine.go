package overlay

// Engine is a floating annotation session drawn by the operating system. Commands and
// events are the JSON protocol shared with T4 Blood ("tipo", "sesion", "ms", ...), so
// the macOS code and the Linux helper stay interchangeable.
type Engine interface {
	// Send queues a command. It must not wait for the UI thread.
	Send(command []byte) error
	// Next returns the next event, or nil when there is none yet. The bytes are only
	// valid until the following call. After an error the
	// session is gone and no more events will arrive.
	Next() ([]byte, error)
	// Close releases the engine after the "cerrar" command.
	Close()
}

const maxEngineMessage = 128 * 1024
