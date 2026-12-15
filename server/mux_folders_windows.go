//go:build windows

package main

import "golang.org/x/sys/windows"

// folderRoots is where a walk up ends: each local drive's root, from the
// drive mask without touching a drive (a mapped network drive is left out:
// reaching it would open an SMB connection, as validCwdForm refuses UNC
// paths for).
func folderRoots() []string {
	mask, err := windows.GetLogicalDrives()
	if err != nil {
		return nil
	}
	var roots []string
	for i := range 26 {
		if mask&(1<<i) == 0 {
			continue
		}
		root := string(rune('A'+i)) + `:\`
		p, err := windows.UTF16PtrFromString(root)
		if err != nil || windows.GetDriveType(p) == windows.DRIVE_REMOTE {
			continue
		}
		roots = append(roots, root)
	}
	return roots
}
