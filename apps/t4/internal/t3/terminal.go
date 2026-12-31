package t3

import (
	"context"
	"fmt"

	"github.com/coder/websocket"
)

type terminalKey struct {
	ThreadID   string `json:"threadId"`
	TerminalID string `json:"terminalId"`
}

type TerminalEvent struct {
	ServerID             string         `json:"serverId"`
	ThreadID             string         `json:"threadId"`
	TerminalID           string         `json:"terminalId"`
	Type                 string         `json:"type"`
	Data                 string         `json:"data,omitempty"`
	Snapshot             map[string]any `json:"snapshot,omitempty"`
	Sequence             *int64         `json:"sequence,omitempty"`
	ExitCode             *int           `json:"exitCode,omitempty"`
	ExitSignal           *int           `json:"exitSignal,omitempty"`
	Message              string         `json:"message,omitempty"`
	Label                string         `json:"label,omitempty"`
	HasRunningSubprocess *bool          `json:"hasRunningSubprocess,omitempty"`
	Cols                 int            `json:"cols,omitempty"`
	Rows                 int            `json:"rows,omitempty"`
}

func (s *ServerSession) emitTerminal(key terminalKey, ev TerminalEvent) {
	ev.ServerID, ev.ThreadID, ev.TerminalID = s.ID, key.ThreadID, key.TerminalID
	if s.cb.OnTerminalEvent != nil {
		s.cb.OnTerminalEvent(ev)
	}
}

func (m *Manager) TerminalOpen(ctx context.Context, serverID, threadID, terminalID, cwd string, cols, rows int) (map[string]any, error) {
	return m.rpc(ctx, serverID, "terminal.open", map[string]any{"threadId": threadID, "terminalId": terminalID, "cwd": cwd, "cols": cols, "rows": rows})
}

func (m *Manager) TerminalWrite(ctx context.Context, serverID, threadID, terminalID, data string) error {
	_, err := m.rpc(ctx, serverID, "terminal.write", map[string]any{"threadId": threadID, "terminalId": terminalID, "data": data})
	return err
}

func (m *Manager) TerminalResize(ctx context.Context, serverID, threadID, terminalID string, cols, rows int) error {
	_, err := m.rpc(ctx, serverID, "terminal.resize", map[string]any{"threadId": threadID, "terminalId": terminalID, "cols": cols, "rows": rows})
	return err
}

func (m *Manager) TerminalClose(ctx context.Context, serverID, threadID, terminalID string) error {
	s, err := m.session(serverID)
	if err != nil {
		return err
	}
	key := terminalKey{threadID, terminalID}
	if _, err = s.Call(ctx, "terminal.close", key); err != nil {
		return err
	}
	return s.detachTerminal(ctx, key)
}

func (s *ServerSession) detachTerminal(ctx context.Context, key terminalKey) error {
	s.mu.Lock()
	for id, k := range s.terminals {
		if k == key {
			delete(s.terminals, id)
			s.mu.Unlock()
			return s.writeRaw(ctx, BuildRPCInterrupt(id))
		}
	}
	s.mu.Unlock()
	return nil
}

// Register before writing so a fast snapshot cannot outrun its subscription.
// T3 snapshot events only carry IDs inside snapshot, unlike output events.
func (m *Manager) TerminalAttach(ctx context.Context, serverID, threadID, terminalID string) error {
	s, err := m.session(serverID)
	if err != nil {
		return err
	}
	key := terminalKey{threadID, terminalID}
	id := s.nextID()
	raw, err := BuildRPCRequest(id, "terminal.attach", key)
	if err != nil {
		return err
	}
	s.mu.Lock()
	c := s.conn
	if c == nil {
		s.mu.Unlock()
		return fmt.Errorf("server not connected")
	}
	for _, k := range s.terminals {
		if k == key {
			s.mu.Unlock()
			return nil
		}
	}
	s.terminals[id] = key
	s.mu.Unlock()
	if err = c.Write(ctx, websocket.MessageText, raw); err != nil {
		s.mu.Lock()
		delete(s.terminals, id)
		s.mu.Unlock()
	}
	return err
}
