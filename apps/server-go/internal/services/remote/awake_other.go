//go:build !windows

package remote

func stayAwakeNative() func() { return func() {} }
