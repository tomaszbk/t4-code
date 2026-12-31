package ssh

import (
	"context"
	"strings"
	"testing"
)

func TestTargetArguments(t *testing.T) {
	user, port, bad := "me", 2222, 70000
	flag := "-oProxyCommand=evil"
	for name, tc := range map[string]struct {
		target Target
		want   string
	}{
		"alias":       {Target{Alias: "asus"}, "-- asus"},
		"full":        {Target{Alias: "asus", Username: &user, Port: &port}, "-l me -p 2222 -- asus"},
		"host only":   {Target{Hostname: "10.0.0.2"}, "-- 10.0.0.2"},
		"option":      {Target{Alias: flag}, ""},
		"option user": {Target{Alias: "asus", Username: &flag}, ""},
		"bad port":    {Target{Alias: "asus", Port: &bad}, ""},
		"empty":       {Target{}, ""},
	} {
		_, args, err := tc.target.args()
		if got := strings.Join(args, " "); got != tc.want || (err != nil) != (tc.want == "") {
			t.Errorf("%s: %q, %v", name, got, err)
		}
	}
}

func TestParseResolved(t *testing.T) {
	got := parseResolved("asus", "user tzbk\nhostname 100.64.0.12\nport 2222\nidentityfile ~/.ssh/id\n")
	if got.Alias != "asus" || got.Hostname != "100.64.0.12" || *got.Username != "tzbk" || *got.Port != 2222 {
		t.Errorf("target = %+v", got)
	}
}

func TestEnsureReportsWhatSSHSaid(t *testing.T) {
	m := NewTunnelManager()
	defer m.CloseAll()
	_, err := m.Ensure(context.Background(), Target{Alias: "host.invalid"}, func(context.Context, string) error {
		return context.DeadlineExceeded
	})
	if err == nil || !strings.Contains(err.Error(), "host.invalid") {
		t.Errorf("err = %v", err)
	}
}
