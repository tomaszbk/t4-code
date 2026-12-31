//go:build ignore

// Signs and verifies T4's latest.json release manifest using the exact Ed25519
// PKCS#8 key and JSON format expected by installed T4 Blood / T4 Go clients.
package main

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
)

const (
	expectedPubHex = "35759399f02d8976bc981c5243195e4352aa6b51f73b98c1205b2c4c89a286ce"
	liveFeedURL    = "https://github.com/tomaszbk/t4-code/releases/latest/download/latest.json"
)

var pkcs8Prefix = []byte{0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20}

func readSeed(path string) ([]byte, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	idx := bytes.Index(raw, pkcs8Prefix)
	if idx < 0 || idx+len(pkcs8Prefix)+32 > len(raw) {
		return nil, fmt.Errorf("key is not Ed25519 PKCS#8")
	}
	seed := make([]byte, 32)
	copy(seed, raw[idx+len(pkcs8Prefix):idx+len(pkcs8Prefix)+32])
	return seed, nil
}

type pkgInfo struct {
	File   string `json:"file"`
	SHA256 string `json:"sha256"`
	Size   int64  `json:"size"`
}

func hashFile(path string) (pkgInfo, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return pkgInfo{}, err
	}
	sum := sha256.Sum256(raw)
	return pkgInfo{
		File:   filepath.Base(path),
		SHA256: hex.EncodeToString(sum[:]),
		Size:   int64(len(raw)),
	}, nil
}

type feedDoc struct {
	Release   string `json:"release"`
	Signature string `json:"signature"`
}

type releaseBody struct {
	Version string   `json:"version"`
	File    string   `json:"file"`
	SHA256  string   `json:"sha256"`
	Size    int64    `json:"size"`
	Android *pkgInfo `json:"android,omitempty"`
	Linux   *pkgInfo `json:"linux,omitempty"`
	Notes   []string `json:"notes"`
}

func verifyFeed(data []byte, pub ed25519.PublicKey) (releaseBody, error) {
	var doc feedDoc
	if err := json.Unmarshal(data, &doc); err != nil {
		return releaseBody{}, err
	}
	sig, err := hex.DecodeString(doc.Signature)
	if err != nil || !ed25519.Verify(pub, []byte(doc.Release), sig) {
		return releaseBody{}, fmt.Errorf("invalid Ed25519 signature")
	}
	var rel releaseBody
	if err := json.Unmarshal([]byte(doc.Release), &rel); err != nil {
		return releaseBody{}, err
	}
	return rel, nil
}

func main() {
	if len(os.Args) < 6 {
		fmt.Fprintf(os.Stderr, "usage: release_feed.go KEY VERSION MAC_ZIP ANDROID_APK NOTES_FILE [OUT_JSON] [LINUX_TAR]\n")
		os.Exit(2)
	}
	keyPath, version, macPath, apkPath, notesPath := os.Args[1], os.Args[2], os.Args[3], os.Args[4], os.Args[5]
	var linuxPkg *pkgInfo
	if len(os.Args) >= 8 && os.Args[7] != "" {
		lp, err := hashFile(os.Args[7])
		if err != nil {
			fmt.Fprintf(os.Stderr, "hash linux: %v\n", err)
			os.Exit(1)
		}
		linuxPkg = &lp
	}

	seed, err := readSeed(keyPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "read key: %v\n", err)
		os.Exit(1)
	}
	priv := ed25519.NewKeyFromSeed(seed)
	pub := priv.Public().(ed25519.PublicKey)
	if hex.EncodeToString(pub) != expectedPubHex {
		fmt.Fprintf(os.Stderr, "public key mismatch: got %s, expected %s\n", hex.EncodeToString(pub), expectedPubHex)
		os.Exit(1)
	}

	// Verify key against the currently published latest.json on GitHub unless rotating keys.
	if os.Getenv("T4_ALLOW_KEY_ROTATION") == "1" {
		fmt.Fprintf(os.Stderr, "skipping live latest.json check (T4_ALLOW_KEY_ROTATION=1)\n")
	} else {
		resp, err := http.Get(liveFeedURL)
		if err != nil {
			fmt.Fprintf(os.Stderr, "fetch live latest.json: %v\n", err)
			os.Exit(1)
		}
		liveData, err := io.ReadAll(io.LimitReader(resp.Body, 256*1024))
		resp.Body.Close()
		if err != nil || resp.StatusCode != 200 {
			fmt.Fprintf(os.Stderr, "live latest.json status %d err=%v\n", resp.StatusCode, err)
			os.Exit(1)
		}
		prev, err := verifyFeed(liveData, pub)
		if err != nil {
			fmt.Fprintf(os.Stderr, "live latest.json verification failed: %v\n", err)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stderr, "verified live release %s with matching key\n", prev.Version)
	}

	mac, err := hashFile(macPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "hash mac: %v\n", err)
		os.Exit(1)
	}
	apk, err := hashFile(apkPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "hash apk: %v\n", err)
		os.Exit(1)
	}
	notesRaw, err := os.ReadFile(notesPath)
	if err != nil {
		fmt.Fprintf(os.Stderr, "read notes: %v\n", err)
		os.Exit(1)
	}
	notes := []string{}
	for _, line := range strings.Split(string(notesRaw), "\n") {
		if t := strings.TrimSpace(line); t != "" {
			notes = append(notes, t)
		}
	}

	rel := releaseBody{
		Version: version,
		File:    mac.File,
		SHA256:  mac.SHA256,
		Size:    mac.Size,
		Android: &apk,
		Linux:   linuxPkg,
		Notes:   notes,
	}
	relBytes, err := json.Marshal(rel)
	if err != nil {
		fmt.Fprintf(os.Stderr, "marshal release: %v\n", err)
		os.Exit(1)
	}
	sig := ed25519.Sign(priv, relBytes)
	outDoc := feedDoc{
		Release:   string(relBytes),
		Signature: hex.EncodeToString(sig),
	}
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", "  ")
	if err := enc.Encode(outDoc); err != nil {
		fmt.Fprintf(os.Stderr, "encode latest.json: %v\n", err)
		os.Exit(1)
	}
	if got, err := verifyFeed(buf.Bytes(), pub); err != nil || got.Version != version {
		fmt.Fprintf(os.Stderr, "self-verify failed: %v\n", err)
		os.Exit(1)
	}

	if len(os.Args) >= 7 {
		if err := os.WriteFile(os.Args[6], buf.Bytes(), 0o644); err != nil {
			fmt.Fprintf(os.Stderr, "write output: %v\n", err)
			os.Exit(1)
		}
	} else {
		os.Stdout.Write(buf.Bytes())
	}
}
