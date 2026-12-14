//go:build !js

package engine

func Launch() error {
	_, err := launch()
	return err
}
