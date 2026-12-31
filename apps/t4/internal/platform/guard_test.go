package platform

import "testing"

func TestApplyGraphicsWorkaroundsLinuxWaylandNvidia(t *testing.T) {
	for _, tc := range []struct {
		name, dmabuf, sync, wantDMABuf, wantSync string
	}{
		{"default", "", "", "0", "1"},
		{"explicit sync", "", "0", "0", "0"},
		{"user disabled DMA-BUF", "1", "", "1", ""},
		{"user enabled DMA-BUF", "0", "", "0", ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			env := map[string]string{"WAYLAND_DISPLAY": "wayland-0"}
			if tc.dmabuf != "" {
				env["WEBKIT_DISABLE_DMABUF_RENDERER"] = tc.dmabuf
			}
			if tc.sync != "" {
				env["__NV_DISABLE_EXPLICIT_SYNC"] = tc.sync
			}
			probe := EnvProbe{
				GOOS:       "linux",
				LookupEnv:  func(k string) (string, bool) { v, ok := env[k]; return v, ok },
				SetEnv:     func(k, v string) error { env[k] = v; return nil },
				PathExists: func(p string) bool { return p == "/dev/nvidia0" },
			}
			if applyGraphicsWorkarounds(probe) != (tc.dmabuf == "") || applyGraphicsWorkarounds(probe) {
				t.Fatal("expected only the initial automatic configuration to change the environment")
			}
			if env["WEBKIT_DISABLE_DMABUF_RENDERER"] != tc.wantDMABuf || env["__NV_DISABLE_EXPLICIT_SYNC"] != tc.wantSync {
				t.Fatalf("unexpected graphics environment: %v", env)
			}
		})
	}
}

func TestApplyGraphicsWorkaroundsSkipsNonLinuxOrX11OrNonNvidia(t *testing.T) {
	cases := []struct {
		name   string
		goos   string
		env    map[string]string
		nvidia bool
	}{
		{name: "darwin", goos: "darwin", env: map[string]string{"WAYLAND_DISPLAY": "wayland-0"}, nvidia: true},
		{name: "linux x11", goos: "linux", env: map[string]string{"XDG_SESSION_TYPE": "x11"}, nvidia: true},
		{name: "linux wayland amd", goos: "linux", env: map[string]string{"WAYLAND_DISPLAY": "wayland-0"}, nvidia: false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			applied := applyGraphicsWorkarounds(EnvProbe{
				GOOS: tc.goos,
				LookupEnv: func(k string) (string, bool) {
					v, ok := tc.env[k]
					return v, ok
				},
				SetEnv: func(k, v string) error {
					tc.env[k] = v
					return nil
				},
				PathExists: func(string) bool { return tc.nvidia },
			})
			if applied {
				t.Fatalf("did not expect workaround for %s", tc.name)
			}
		})
	}
}
