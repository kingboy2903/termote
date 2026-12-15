//go:build !windows

package main

// folderRoots is where a walk up ends.
func folderRoots() []string { return []string{"/"} }
