package main

import (
	"bytes"
	"compress/gzip"
	"errors"
	"io"
	"io/fs"
)

// gzipFS serves a client whose text files the build stored as <name>.gz, under their own
// names. WebKit's scheme handlers do not unpack responses, so T4 does it here.
type gzipFS struct{ fs.FS }

func (g gzipFS) Open(name string) (fs.File, error) {
	file, err := g.FS.Open(name)
	if !errors.Is(err, fs.ErrNotExist) {
		return file, err
	}
	packed, gzErr := g.FS.Open(name + ".gz")
	if gzErr != nil {
		return nil, err
	}
	defer packed.Close()
	info, err := packed.Stat()
	if err != nil {
		return nil, err
	}
	reader, err := gzip.NewReader(packed)
	if err != nil {
		return nil, err
	}
	data, err := io.ReadAll(reader)
	if err != nil {
		return nil, err
	}
	return &unpackedFile{Reader: bytes.NewReader(data), info: unpackedInfo{info, name, int64(len(data))}}, nil
}

type unpackedFile struct {
	*bytes.Reader
	info unpackedInfo
}

func (f *unpackedFile) Stat() (fs.FileInfo, error) { return f.info, nil }
func (f *unpackedFile) Close() error               { return nil }

type unpackedInfo struct {
	fs.FileInfo
	name string
	size int64
}

func (i unpackedInfo) Name() string { return i.name }
func (i unpackedInfo) Size() int64  { return i.size }
