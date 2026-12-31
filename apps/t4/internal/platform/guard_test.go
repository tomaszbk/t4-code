package platform

import "testing"

func TestApplyGraphicsWorkaroundsLinuxWaylandNvidia(t *testing.T) {
	env := map[string]string{
		"WAYLAND_DISPLAY": "wayland-0",
	}
	applied := applyGraphicsWorkarounds(EnvProbe{
		GOOS: "linux",
		LookupEnv: func(k string) (string, bool) {
			v, ok := env[k]
			return v, ok
		},
		SetEnv: func(k, v string) error {
			env[k] = v
			return nil
		},
		PathExists: func(p string) bool {
			return p == "/dev/nvidia0"
		},
	})
	if !applied {
		t.Fatal("expected workaround to be applied on Linux Wayland + NVIDIA")
	}
	if env["WEBKIT_DISABLE_DMABUF_RENDERER"] != "1" {
		t.Fatalf("expected WEBKIT_DISABLE_DMABUF_RENDERER=1, got %q", env["WEBKIT_DISABLE_DMABUF_RENDERER"])
	}
}

func TestApplyGraphicsWorkaroundsRespectsUserOverride(t *testing.T) {
	env := map[string]string{
		"XDG_SESSION_TYPE":               "wayland",
		"WEBKIT_DISABLE_DMABUF_RENDERER": "0",
	}
	applied := applyGraphicsWorkarounds(EnvProbe{
		GOOS: "linux",
		LookupEnv: func(k string) (string, bool) {
			v, ok := env[k]
			return v, ok
		},
		SetEnv: func(k, v string) error {
			env[k] = v
			return nil
		},
		PathExists: func(p string) bool { return true },
	})
	if applied {
		t.Fatal("expected workaround NOT to override explicit user env")
	}
	if env["WEBKIT_DISABLE_DMABUF_RENDERER"] != "0" {
		t.Fatalf("expected explicit 0 to be preserved, got %q", env["WEBKIT_DISABLE_DMABUF_RENDERER"])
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
