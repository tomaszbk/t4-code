package ssh

import "testing"

func TestParseEcoHosts(t *testing.T) {
	out := `
linux-origins	192.168.1.40:8443	/Users/tzbk/.eco/origins-client.key	small-magic-back
macbookair	192.168.1.46:8444	/Users/tzbk/.eco/server.key	
cachyos-x86	192.168.1.40:18443	/Users/tzbk/.eco/server.key	
`
	hosts := ParseEcoHosts(out)
	if len(hosts) != 3 {
		t.Fatalf("expected 3 hosts, got %d: %+v", len(hosts), hosts)
	}
	if hosts[0].Alias != "linux-origins" || hosts[0].HostName != "192.168.1.40" || hosts[0].Port != 8443 {
		t.Fatalf("unexpected first host: %+v", hosts[0])
	}
	if hosts[2].Alias != "cachyos-x86" || hosts[2].HostName != "192.168.1.40" || hosts[2].Port != 18443 {
		t.Fatalf("unexpected third host: %+v", hosts[2])
	}
}
