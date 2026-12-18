package cloudauth

import "runtime"

func platformName() string { return runtime.GOOS }
