//go:build !android || !cgo || server

package main

func openOnPhone(string) bool { return false }

func paintSystemBars(string, bool) {}

func configurePhoneEco() {}
