package ssh

import "testing"

func TestTargetValidation(t *testing.T) {
	for name, tc := range map[string]struct {
		target Target
		want   string
	}{
		"alias":     {Target{Alias: "cachyos-x86"}, "cachyos-x86"},
		"host only": {Target{Hostname: "192.168.1.40"}, "192.168.1.40"},
		"flag":      {Target{Alias: "-oBad=1"}, ""},
		"spaces":    {Target{Alias: "bad host"}, ""},
		"empty":     {Target{}, ""},
	} {
		got, err := tc.target.hostName()
		if got != tc.want || (err != nil) != (tc.want == "") {
			t.Errorf("%s: got %q, err=%v", name, got, err)
		}
	}
}
