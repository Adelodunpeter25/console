// File-type icon resolution: a path, file name or code-fence language to
// the icon key clients render (assets/icons/file-types/<key>.svg). Ported
// from console-shared icons.rs, which remains the client-side fallback for
// paths that never crossed the server (restored tabs, local dialogs) until
// the client migration completes.
package fs

import "strings"

// FileIconKey resolves a path or file name to its icon key.
func FileIconKey(pathOrName string) string {
	name := pathOrName
	if i := strings.LastIndexAny(name, "/\\"); i >= 0 {
		name = name[i+1:]
	}
	name = strings.ToLower(name)
	if key := namedFileIcon(name); key != "" {
		return key
	}
	ext := ""
	if dot := strings.LastIndexByte(name, '.'); dot > 0 {
		ext = name[dot+1:]
	}
	if key, ok := extensionIconKeys[ext]; ok {
		return key
	}
	return "file"
}

// LanguageIconKey resolves a fenced-code language tag to its icon key, or ""
// for an unknown tag so callers can show a text-only header.
func LanguageIconKey(tag string) string {
	return languageIconKeys[strings.ToLower(strings.TrimSpace(tag))]
}

func namedFileIcon(name string) string {
	switch {
	case strings.HasPrefix(name, "readme"):
		return "readme"
	case strings.HasPrefix(name, "license"), strings.HasPrefix(name, "licence"), strings.HasPrefix(name, "copying"):
		return "certificate"
	case strings.HasPrefix(name, "dockerfile"), strings.HasPrefix(name, "compose."):
		return "docker"
	case name == "cmakelists.txt", strings.HasPrefix(name, "cmake."):
		return "cmake"
	case name == "makefile", strings.HasPrefix(name, "makefile."), name == "justfile":
		return "makefile"
	case name == "cargo.toml", name == "cargo.lock", name == "rust-toolchain.toml":
		return "rust"
	case name == "go.mod", name == "go.sum", name == "go.work":
		return "go"
	case name == "pyproject.toml", name == "pipfile", strings.HasPrefix(name, "requirements"):
		return "python"
	case name == "bun.lock", name == "bun.lockb", name == "bunfig.toml":
		return "bun"
	case strings.HasPrefix(name, "pnpm-"), name == ".pnpmfile.cjs":
		return "pnpm"
	case name == "yarn.lock", strings.HasPrefix(name, ".yarnrc"):
		return "yarn"
	case name == "package.json":
		return "nodejs"
	case name == "package-lock.json":
		return "npm"
	case strings.HasPrefix(name, "tsconfig."), name == "tsconfig.json":
		return "typescript"
	case strings.HasPrefix(name, "jsconfig."), name == "jsconfig.json":
		return "javascript"
	case name == ".gitignore", name == ".gitattributes", name == ".gitmodules", name == ".gitconfig":
		return "git"
	case name == ".editorconfig":
		return "editorconfig"
	case strings.HasPrefix(name, ".env"):
		return "settings"
	case strings.HasPrefix(name, ".prettier"), strings.HasPrefix(name, "prettier.config."):
		return "prettier"
	case strings.HasPrefix(name, ".eslint"), strings.HasPrefix(name, "eslint.config."):
		return "eslint"
	case name == "biome.json":
		return "biome"
	case strings.HasPrefix(name, ".babel"), strings.HasPrefix(name, "babel.config."):
		return "babel"
	case strings.HasPrefix(name, ".stylelint"), strings.HasPrefix(name, "stylelint.config."):
		return "stylelint"
	case strings.HasPrefix(name, "vite.config."):
		return "vite"
	case strings.HasPrefix(name, "vitest.config."), strings.HasPrefix(name, "vitest.workspace."):
		return "vitest"
	case strings.HasPrefix(name, "webpack."):
		return "webpack"
	case strings.HasPrefix(name, "rollup.config."):
		return "rollup"
	case strings.HasPrefix(name, "next.config."), name == "next-env.d.ts":
		return "next"
	case strings.HasPrefix(name, "nuxt.config."), name == ".nuxtrc":
		return "nuxt"
	case strings.HasPrefix(name, "astro.config."):
		return "astro"
	case name == "angular.json", strings.HasSuffix(name, ".component.ts"):
		return "angular"
	case name == "nest-cli.json":
		return "nest"
	case strings.HasPrefix(name, "tailwind.config."):
		return "tailwindcss"
	case strings.HasPrefix(name, "svelte.config."):
		return "svelte"
	case strings.HasPrefix(name, "vue.config."):
		return "vue"
	case name == "firebase.json", name == ".firebaserc":
		return "firebase"
	case name == "supabase.toml":
		return "supabase"
	case strings.HasPrefix(name, "prisma.config."):
		return "prisma"
	case name == "turbo.json":
		return "turborepo"
	case strings.HasPrefix(name, "deno.json"), name == "deno.lock":
		return "deno"
	case name == ".gitlab-ci.yml", name == ".gitlab-ci.yaml":
		return "gitlab"
	case name == "kustomization.yaml", name == "kustomization.yml":
		return "kubernetes"
	case name == "chart.yaml", name == "values.yaml":
		return "helm"
	case name == "nginx.conf":
		return "nginx"
	case name == ".nvmrc", name == ".node-version":
		return "nodejs"
	case name == "build.gradle", name == "settings.gradle", name == "gradlew", name == "gradlew.bat":
		return "gradle"
	case strings.Contains(name, ".stories."), strings.Contains(name, ".story."):
		return "storybook"
	case name == "gemfile", name == "gemfile.lock":
		return "ruby"
	case name == "pom.xml":
		return "java"
	default:
		return ""
	}
}

var languageIconKeys = map[string]string{
	"astro":       "astro",
	"bash":        "console",
	"c":           "c",
	"c#":          "csharp",
	"c++":         "cpp",
	"cc":          "cpp",
	"cfg":         "settings",
	"cjs":         "javascript",
	"class":       "java",
	"clj":         "clojure",
	"cljc":        "clojure",
	"cljs":        "clojure",
	"clojure":     "clojure",
	"cls":         "tex",
	"cmake":       "cmake",
	"cmakelists":  "cmake",
	"conf":        "settings",
	"config":      "settings",
	"console":     "console",
	"cpp":         "cpp",
	"cr":          "crystal",
	"crystal":     "crystal",
	"cs":          "csharp",
	"csharp":      "csharp",
	"css":         "css",
	"cts":         "typescript",
	"cxx":         "cpp",
	"dart":        "dart",
	"diff":        "diff",
	"docker":      "docker",
	"dockerfile":  "docker",
	"edn":         "clojure",
	"elixir":      "elixir",
	"elm":         "elm",
	"erl":         "erlang",
	"erlang":      "erlang",
	"ex":          "elixir",
	"exs":         "elixir",
	"fish":        "console",
	"gemfile":     "ruby",
	"go":          "go",
	"golang":      "go",
	"gql":         "graphql",
	"graphql":     "graphql",
	"h":           "c",
	"haskell":     "haskell",
	"helm":        "helm",
	"hh":          "cpp",
	"hpp":         "cpp",
	"hrl":         "erlang",
	"hs":          "haskell",
	"htm":         "html",
	"html":        "html",
	"hxx":         "cpp",
	"ini":         "settings",
	"java":        "java",
	"javascript":  "javascript",
	"jl":          "julia",
	"js":          "javascript",
	"json":        "json",
	"json5":       "json",
	"jsonc":       "json",
	"jsx":         "react",
	"julia":       "julia",
	"kotlin":      "kotlin",
	"kt":          "kotlin",
	"kts":         "kotlin",
	"less":        "css",
	"lhs":         "haskell",
	"lua":         "lua",
	"m":           "c",
	"make":        "makefile",
	"makefile":    "makefile",
	"markdown":    "markdown",
	"md":          "markdown",
	"mdx":         "markdown",
	"mjs":         "javascript",
	"ml":          "ocaml",
	"mli":         "ocaml",
	"mm":          "cpp",
	"mts":         "typescript",
	"mysql":       "database",
	"nix":         "nix",
	"node":        "javascript",
	"ocaml":       "ocaml",
	"patch":       "diff",
	"perl":        "perl",
	"php":         "php",
	"pl":          "perl",
	"plist":       "xml",
	"pm":          "perl",
	"postgres":    "database",
	"postgresql":  "database",
	"powershell":  "powershell",
	"prisma":      "prisma",
	"proto":       "proto",
	"ps1":         "powershell",
	"psm1":        "powershell",
	"py":          "python",
	"pyi":         "python",
	"python":      "python",
	"python3":     "python",
	"pyw":         "python",
	"rake":        "ruby",
	"rb":          "ruby",
	"rs":          "rust",
	"ruby":        "ruby",
	"rust":        "rust",
	"sass":        "sass",
	"sbt":         "scala",
	"sc":          "scala",
	"scala":       "scala",
	"scss":        "sass",
	"sh":          "console",
	"shell":       "console",
	"shellscript": "console",
	"sol":         "solidity",
	"solidity":    "solidity",
	"sql":         "database",
	"sqlite":      "database",
	"sty":         "tex",
	"svelte":      "svelte",
	"svg":         "svg",
	"swift":       "swift",
	"terraform":   "terraform",
	"tex":         "tex",
	"tf":          "terraform",
	"tfvars":      "terraform",
	"toml":        "settings",
	"ts":          "typescript",
	"tsx":         "react",
	"typescript":  "typescript",
	"vue":         "vue",
	"wasm":        "webassembly",
	"wat":         "webassembly",
	"webassembly": "webassembly",
	"xml":         "xml",
	"xsl":         "xml",
	"yaml":        "yaml",
	"yml":         "yaml",
	"zig":         "zig",
	"zsh":         "console",
}

var extensionIconKeys = map[string]string{
	"rs":       "rust",
	"js":       "javascript",
	"mjs":      "javascript",
	"cjs":      "javascript",
	"ts":       "typescript",
	"mts":      "typescript",
	"cts":      "typescript",
	"jsx":      "react",
	"tsx":      "react",
	"py":       "python",
	"pyi":      "python",
	"pyw":      "python",
	"go":       "go",
	"c":        "c",
	"h":        "c",
	"m":        "c",
	"cc":       "cpp",
	"cpp":      "cpp",
	"cxx":      "cpp",
	"hh":       "cpp",
	"hpp":      "cpp",
	"hxx":      "cpp",
	"mm":       "cpp",
	"cs":       "csharp",
	"swift":    "swift",
	"kt":       "kotlin",
	"kts":      "kotlin",
	"java":     "java",
	"class":    "java",
	"rb":       "ruby",
	"php":      "php",
	"html":     "html",
	"htm":      "html",
	"css":      "css",
	"less":     "css",
	"scss":     "sass",
	"sass":     "sass",
	"json":     "json",
	"jsonc":    "json",
	"jsonl":    "json",
	"yaml":     "yaml",
	"yml":      "yaml",
	"toml":     "settings",
	"ini":      "settings",
	"cfg":      "settings",
	"conf":     "settings",
	"config":   "settings",
	"xml":      "xml",
	"xsl":      "xml",
	"plist":    "xml",
	"md":       "markdown",
	"mdx":      "markdown",
	"markdown": "markdown",
	"sh":       "console",
	"bash":     "console",
	"zsh":      "console",
	"fish":     "console",
	"ps1":      "powershell",
	"psm1":     "powershell",
	"sql":      "database",
	"db":       "database",
	"sqlite":   "database",
	"sqlite3":  "database",
	"csv":      "database",
	"xls":      "database",
	"xlsx":     "database",
	"png":      "image",
	"jpg":      "image",
	"jpeg":     "image",
	"gif":      "image",
	"webp":     "image",
	"avif":     "image",
	"ico":      "image",
	"tiff":     "image",
	"svg":      "svg",
	"pdf":      "pdf",
	"mp3":      "audio",
	"wav":      "audio",
	"flac":     "audio",
	"ogg":      "audio",
	"m4a":      "audio",
	"mp4":      "video",
	"mov":      "video",
	"avi":      "video",
	"webm":     "video",
	"mkv":      "video",
	"zip":      "zip",
	"gz":       "zip",
	"tgz":      "zip",
	"bz2":      "zip",
	"xz":       "zip",
	"7z":       "zip",
	"rar":      "zip",
	"tar":      "zip",
	"jar":      "zip",
	"wasm":     "webassembly",
	"wat":      "webassembly",
	"svelte":   "svelte",
	"vue":      "vue",
	"tf":       "terraform",
	"tfvars":   "terraform",
	"graphql":  "graphql",
	"gql":      "graphql",
	"lua":      "lua",
	"dart":     "dart",
	"astro":    "astro",
	"coffee":   "coffee",
	"cson":     "coffee",
	"cr":       "crystal",
	"ex":       "elixir",
	"exs":      "elixir",
	"elm":      "elm",
	"erl":      "erlang",
	"hrl":      "erlang",
	"clj":      "clojure",
	"cljs":     "clojure",
	"cljc":     "clojure",
	"edn":      "clojure",
	"hs":       "haskell",
	"lhs":      "haskell",
	"hx":       "haxe",
	"hxml":     "haxe",
	"jinja":    "jinja",
	"jinja2":   "jinja",
	"j2":       "jinja",
	"jl":       "julia",
	"ml":       "ocaml",
	"mli":      "ocaml",
	"pl":       "perl",
	"pm":       "perl",
	"prisma":   "prisma",
	"pug":      "pug",
	"jade":     "pug",
	"scala":    "scala",
	"sbt":      "scala",
	"sc":       "scala",
	"sol":      "solidity",
	"tex":      "tex",
	"sty":      "tex",
	"cls":      "tex",
	"xaml":     "xaml",
	"zig":      "zig",
	"nix":      "nix",
	"proto":    "proto",
	"diff":     "diff",
	"patch":    "diff",
	"exe":      "exe",
	"dll":      "exe",
	"so":       "exe",
	"dylib":    "exe",
	"lock":     "lock",
	"env":      "settings",
}
