package github

import (
	"context"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

type ArgSpec struct {
	Type     string
	Required bool
	Doc      string
}

type methodDef struct {
	name               string
	description        string
	requiresFullAccess bool
	args               map[string]ArgSpec
	handler            func(*Runtime, context.Context, map[string]any) (*jskernel.Result, error)
}

func (d methodDef) argNames() []string {
	names := make([]string, 0, len(d.args))
	for name := range d.args {
		names = append(names, name)
	}
	sort.Slice(names, func(i, j int) bool {
		ri, rj := d.args[names[i]].Required, d.args[names[j]].Required
		if ri != rj {
			return ri
		}
		return names[i] < names[j]
	})
	return names
}

func (d methodDef) signatureArgs() string {
	if len(d.args) == 0 {
		return "()"
	}
	parts := make([]string, 0, len(d.args))
	for _, name := range d.argNames() {
		if d.args[name].Required {
			parts = append(parts, name)
		} else {
			parts = append(parts, name+"?")
		}
	}
	return "({" + strings.Join(parts, ", ") + "})"
}
