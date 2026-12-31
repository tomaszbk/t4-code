package ssh

import "testing"

func TestParseConfig(t *testing.T) {
	cfg := `
# Global defaults
Host *
    ServerAliveInterval 60

Host cachyos-x86
    HostName 100.64.0.12
    User tzbk
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host macbook-air
    HostName=macbook-air.tail.ts.net
    User=tzbk
`
	hosts := ParseConfig(cfg, "")
	if len(hosts) != 2 {
		t.Fatalf("expected 2 concrete hosts, got %d: %+v", len(hosts), hosts)
	}
	if hosts[0].Alias != "cachyos-x86" || hosts[0].HostName != "100.64.0.12" || hosts[0].Port != 2222 || hosts[0].User != "tzbk" {
		t.Fatalf("unexpected first host: %+v", hosts[0])
	}
	if hosts[1].Alias != "macbook-air" || hosts[1].HostName != "macbook-air.tail.ts.net" || hosts[1].Port != 22 {
		t.Fatalf("unexpected second host: %+v", hosts[1])
	}
}
