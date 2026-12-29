package session

import "github.com/Adelodunpeter25/console/apps/server-go/internal/utils"

// ConductorFeature is the name the choice is saved under.
const ConductorFeature = "conductor"

// ConductorEnabled reports whether the Conductor experiment is on. It decides
// what may start; anything already started finishes either way.
func ConductorEnabled() bool {
	return utils.FeatureOr(utils.ConsoleStorageDir(), ConductorFeature, false)
}

func SetConductor(on bool) error {
	return utils.SetFeature(utils.ConsoleStorageDir(), ConductorFeature, on)
}
