// Random "adjective-city" names, e.g. "quiet-austin". Both git worktrees and
// session boxes use these names for the directories they create.
package utils

import "math/rand"

var codenameAdjectives = []string{
	"quiet", "bright", "swift", "calm", "bold", "lucky", "sharp", "cozy",
	"wild", "merry", "brave", "clever", "gentle", "jolly", "keen", "misty",
	"noble", "plain", "rapid", "silent", "tidy", "vivid", "warm", "young",
	"zesty",
}

var codenameCities = []string{
	"austin", "denver", "boston", "dallas", "phoenix", "tucson", "miami",
	"atlanta", "chicago", "seattle", "portland", "fresno", "tampa", "dayton",
	"buffalo", "newark", "salem", "aspen", "sedona", "tahoe", "olympia",
	"juneau", "helena", "laramie", "marfa", "savannah", "charleston",
	"raleigh", "tulsa", "wichita",
}

// RandomCodename returns a random adjective-city pair. Callers retry on
// collision since the word-pair space is small and sessions can roll the same
// name concurrently.
func RandomCodename() string {
	adj := codenameAdjectives[rand.Intn(len(codenameAdjectives))]
	city := codenameCities[rand.Intn(len(codenameCities))]
	return adj + "-" + city
}
