package simuse

import (
	"context"
	"fmt"
	"sort"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

type ArgSpec struct {
	Type     string
	Required bool
	Doc      string
}

type methodDef struct {
	name        string
	description string
	args        map[string]ArgSpec
	handler     func(*Runtime, context.Context, map[string]any) (*jskernel.Result, error)
}

func str(required bool, doc string) ArgSpec     { return ArgSpec{"string", required, doc} }
func num(required bool, doc string) ArgSpec     { return ArgSpec{"number", required, doc} }
func boolean(required bool, doc string) ArgSpec { return ArgSpec{"boolean", required, doc} }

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

func kernelMethods(r *Runtime) []jskernel.Method {
	catalog := simCatalog()
	methods := make([]jskernel.Method, 0, len(catalog))
	for _, def := range catalog {
		def := def
		allowed := def.argNames()
		if def.name == "boot" {
			allowed = append(allowed, "name")
		}
		methods = append(methods, jskernel.Method{
			Name: def.name,
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				if err := jskernel.OnlyArgs(args, allowed...); err != nil {
					return nil, err
				}
				out, err := def.handler(r, ctx, args)
				if err != nil {
					// The device may be gone.
					if svc := r.manager.deviceService(); svc != nil {
						svc.ForgetDevices()
					}
				}
				return out, err
			},
		})
	}
	return methods
}

func MethodSignatures() []string {
	catalog := simCatalog()
	out := make([]string, 0, len(catalog))
	for _, def := range catalog {
		out = append(out, "sim."+def.name+def.signatureArgs())
	}
	return out
}

func findMethod(name string) (methodDef, bool) {
	name = strings.TrimPrefix(strings.TrimSpace(name), "sim.")
	for _, def := range simCatalog() {
		if def.name == name {
			return def, true
		}
	}
	return methodDef{}, false
}

func (d methodDef) argSummary() string {
	parts := make([]string, 0, len(d.args))
	for _, name := range d.argNames() {
		if d.args[name].Required {
			parts = append(parts, name+"*")
		} else {
			parts = append(parts, name+"?")
		}
	}
	return strings.Join(parts, ", ")
}

func scoreMethod(def methodDef, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(def.name)
	desc := strings.ToLower(def.description)
	var argText strings.Builder
	for argName, spec := range def.args {
		argText.WriteString(strings.ToLower(argName + " " + spec.Doc + " "))
	}
	score := 0
	for _, word := range words {
		switch {
		case strings.Contains(name, word):
			score += 3
		case strings.Contains(desc, word) || strings.Contains(argText.String(), word):
			score++
		default:
			return 0
		}
	}
	return score
}

func helpHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	query, _ := args["query"].(string)
	var matches []methodDef
	for _, def := range simCatalog() {
		if scoreMethod(def, query) > 0 {
			matches = append(matches, def)
		}
	}
	if len(matches) == 0 {
		return marshalResult(map[string]any{"matches": []any{}, "note": "no methods matched; try sim.help() to list everything"})
	}
	sort.SliceStable(matches, func(i, j int) bool { return scoreMethod(matches[i], query) > scoreMethod(matches[j], query) })
	out := make([]map[string]any, 0, len(matches))
	for _, def := range matches {
		entry := map[string]any{"name": "sim." + def.name, "description": def.description}
		if s := def.argSummary(); s != "" {
			entry["args"] = s
		}
		out = append(out, entry)
	}
	return marshalResult(map[string]any{"matches": out})
}

func describeHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	name, _ := args["name"].(string)
	if name == "" {
		return nil, fmt.Errorf("name is required")
	}
	def, ok := findMethod(name)
	if !ok {
		return nil, fmt.Errorf("unknown sim method %q; call sim.help({query: %q}) to find it", name, strings.TrimPrefix(name, "sim."))
	}
	list := make([]map[string]any, 0, len(def.args))
	for _, argName := range def.argNames() {
		spec := def.args[argName]
		list = append(list, map[string]any{"name": argName, "type": spec.Type, "required": spec.Required, "doc": spec.Doc})
	}
	return marshalResult(map[string]any{"name": "sim." + def.name, "description": def.description, "args": list})
}

func marshalResult(value any) (*jskernel.Result, error) {
	data, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: data}, nil
}
