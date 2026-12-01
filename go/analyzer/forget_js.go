//go:build js

package analyzer

// Forget drops the projects and severities read so far, for a host that checks the same
// file again after its configuration changed, as the playground does on each edit.
func Forget() {
	projects.Clear()
	severitiesOf.Clear()
}
