package codemode

// bootstrapScript initializes the ergonomic JavaScript primitives mirroring
// Claude Code's REPL environment. It connects to the underlying __harness bridge.
const bootstrapScript = `
(function() {
    const bridge = globalThis.__harness;

    // Calls run one at a time by default. Reads, searches, fetches and shell
    // commands that a script starts together, as in Promise.all, are collected
    // for a moment and handed to Go as one batch, which runs them side by side.
    // The batch settles as a whole.
    let queue = [];

    // The server that calls being made right now are for, null for this one.
    // Every builtin makes its call before its first await, so setting this
    // around a builtin's start is enough.
    let activeServer = null;

    function onServer(name, start) {
        const before = activeServer;
        activeServer = name;
        try {
            return start();
        } finally {
            activeServer = before;
        }
    }

    function flushQueue() {
        const evalID = queue.length ? bridge.evalID({}) : 0;
        // An interrupted script can leave calls behind; the next one must not
        // run them.
        const jobs = queue.filter(job => job.evalID === evalID);
        queue = [];
        if (jobs.length === 0) return;
        if (jobs.length === 1) {
            try {
                jobs[0].resolve(bridge.call(jobs[0].call));
            } catch (err) {
                jobs[0].reject(err);
            }
            return;
        }
        let outcomes;
        try {
            outcomes = bridge.callAll({ calls: jobs.map(job => job.call) });
        } catch (err) {
            jobs.forEach(job => job.reject(err));
            return;
        }
        jobs.forEach((job, i) => {
            if (outcomes[i].error !== undefined) job.reject(new Error(outcomes[i].error));
            else job.resolve(outcomes[i].value);
        });
    }

    // Everything else keeps its place in the script: calls queued before it
    // finish first.
    function callNow(call) {
        flushQueue();
        if (activeServer !== null) call.server = activeServer;
        return bridge.call(call);
    }

    function callTogether(call) {
        if (activeServer !== null) call.server = activeServer;
        return new Promise((resolve, reject) => {
            queue.push({ call: call, resolve: resolve, reject: reject, evalID: bridge.evalID({}) });
            // A few turns of the microtask queue let sibling calls join, since
            // $ starts one turn later than file().
            Promise.resolve().then(() => {}).then(() => {}).then(flushQueue);
        });
    }

    const parallelTools = { readFile: true, glob: true, grep: true, listDir: true, webFetch: true, webSearch: true };

    // Tools answer with text or with parts. An image part comes with a text
    // part describing it, and reaches the model by itself.
    function textOf(res) {
        if (typeof res === "string") return res;
        const part = Array.isArray(res) && res.find(p => p && typeof p.text === "string");
        if (part) return part.text;
        if (res && typeof res.text === "string") return res.text;
        return typeof res === "object" ? JSON.stringify(res) : String(res);
    }

    // {data: true} asks a builtin for typed values instead of text. It is this
    // layer's option, so it must not reach the tool.
    function takeData(input) {
        const data = input.data === true;
        delete input.data;
        return data;
    }

    // Extra facts about a list, hidden from printing and iteration.
    function withFlags(list, flags) {
        for (const name in flags) {
            Object.defineProperty(list, name, { value: flags[name], enumerable: false });
        }
        return list;
    }

    // tools.<name>(input) dynamic Proxy
    globalThis.tools = new Proxy({}, {
        get(target, prop) {
            if (typeof prop === "symbol" || prop === "then" || prop === "toJSON" || prop === "constructor") {
                return undefined;
            }
            return async function(input) {
                // Copied, because a queued call must not see later changes to it.
                const call = { tool: String(prop), input: Object.assign({}, input || {}) };
                return await (parallelTools[call.tool] === true ? callTogether(call) : callNow(call));
            };
        }
    });

    // file(path, [startLine], [endLine]) or file(path, { startLine, endLine }).
    globalThis.file = async function(path, a, b) {
        const input = { path: String(path) };
        if (a && typeof a === "object") {
            Object.assign(input, a);
        } else {
            if (a) input.startLine = a;
            if (b) input.endLine = b;
        }
        return textOf(await callTogether({ tool: "readFile", input: input }));
    };
    globalThis.readFile = globalThis.file;

    // fileRaw(path): exact file bytes, no header or line numbers. Use this (not
    // file()) for read-modify-write.
    globalThis.fileRaw = async function(path, opts) {
        return await globalThis.file(path, Object.assign({}, opts || {}, { raw: true }));
    };
    globalThis.readRaw = globalThis.fileRaw;

    // String(undefined) is the text "undefined", which would be written to
    // disk as if intended. File-content arguments must be real strings:
    // fail loud here so a typoed variable cannot corrupt a target file.
    function reqStr(v, name) {
        if (v === undefined || v === null) throw new TypeError(name + " is required, got " + String(v));
        return String(v);
    }

    function reqPath(v, name) {
        const p = reqStr(v, name);
        if (/^(undefined|null|NaN)/.test(p)) throw new TypeError(name + " starts with \"" + p.slice(0, 9) + "\": a variable in the path was never set (" + p + ")");
        return p;
    }

    globalThis.write = async function(path, content) {
        return await callNow({ tool: "writeFile", input: { path: reqPath(path, "write path"), content: reqStr(content, "write content") } });
    };
    globalThis.writeFile = globalThis.write;

    globalThis.edit = async function(path, oldContent, newContent) {
        return await callNow({
            tool: "editFile",
            input: {
                path: reqPath(path, "edit path"),
                oldContent: reqStr(oldContent, "edit oldContent"),
                newContent: reqStr(newContent, "edit newContent")
            }
        });
    };
    globalThis.editFile = globalThis.edit;

    globalThis.glob = async function(pattern, root) {
        const input = { pattern: String(pattern) };
        if (root && typeof root === "object") {
            Object.assign(input, root);
        } else if (root) {
            input.root = String(root);
        }
        const capped = input.maxResults === undefined;
        if (capped) input.maxResults = 20000;
        const res = await callTogether({ tool: "glob", input: input, data: true });
        // A silently shortened list would make a script that edits or counts
        // "all" files wrong.
        if (capped && res.truncated) {
            throw new Error("glob(" + JSON.stringify(input.pattern) + ") matches more than " + input.maxResults + " files. Narrow the pattern or root, or pass maxResults to accept a partial list (the array then has truncated = true).");
        }
        return withFlags(res.paths, { truncated: res.truncated });
    };

    globalThis.grep = async function(pattern, options) {
        const input = pattern && typeof pattern === "object"
            ? Object.assign({}, pattern)
            : Object.assign({ pattern: String(pattern) }, options || {});
        // Models reach for glob/path; the tool takes include/root.
        if (input.glob !== undefined && input.include === undefined) input.include = input.glob;
        if (input.path !== undefined && input.root === undefined) input.root = input.path;
        delete input.glob;
        delete input.path;
        if (!takeData(input)) return await callTogether({ tool: "grep", input: input });
        if (input.maxResults === undefined) input.maxResults = 5000;
        const res = await callTogether({ tool: "grep", input: input, data: true });
        return withFlags(res.matches, { truncated: res.truncated, note: res.note });
    };

    globalThis.list = async function(path, options) {
        const input = Object.assign({ path: String(path || ".") }, options || {});
        return await callTogether({ tool: "listDir", input: input, data: takeData(input) });
    };
    globalThis.listDir = globalThis.list;

    globalThis.fetch = async function(url, options) {
        const input = Object.assign({}, typeof url === "object" ? url : { url: String(url) }, options || {});
        if (!takeData(input)) return textOf(await callTogether({ tool: "webFetch", input: input }));
        input.raw = true;
        const res = await callTogether({ tool: "webFetch", input: input, data: true });
        return {
            url: res.url,
            status: res.status,
            ok: res.status >= 200 && res.status < 300,
            headers: res.headers,
            truncated: res.truncated,
            text() { return res.body; },
            json() { return JSON.parse(res.body); }
        };
    };
    globalThis.webFetch = globalThis.fetch;

    globalThis.webSearch = async function(query, options) {
        const input = typeof query === "object" ? query : Object.assign({ query: String(query) }, options || {});
        return textOf(await callTogether({ tool: "webSearch", input: input }));
    };

    // batchWrite(files, [options]): files is [{path, content}, ...].
    globalThis.batchWrite = async function(files, options) {
        if (!Array.isArray(files)) throw new TypeError("batchWrite files must be an array");
        const checked = files.map(function(f, i) {
            if (!f || typeof f !== "object") throw new TypeError("batchWrite files[" + i + "] must be an object");
            return Object.assign({}, f, { path: reqStr(f.path, "batchWrite files[" + i + "].path"), content: reqStr(f.content, "batchWrite files[" + i + "].content") });
        });
        const input = Object.assign({ files: checked }, options || {});
        return await callNow({ tool: "batchWrite", input: input });
    };

    globalThis.render = async function(input) {
        return await callNow({ tool: "render", input: input });
    };
    globalThis.showMedia = async function(pathOrOpts, opts) {
        const input = typeof pathOrOpts === "object" && pathOrOpts !== null
            ? pathOrOpts
            : Object.assign({ path: String(pathOrOpts || "") }, opts || {});
        return await callNow({ tool: "showMedia", input: input });
    };
    globalThis.renderImage = globalThis.showMedia;
    globalThis.showImage = globalThis.showMedia;
    globalThis.viewMedia = async function(input) {
        return await callNow({ tool: "viewMedia", input: input });
    };
    globalThis.renderPreview = async function(input) {
        return await callNow({ tool: "preview", input: input });
    };

    globalThis.readChat = async function(ref, limit) {
        const input = { ref: String(ref) };
        if (limit && typeof limit === "object") {
            Object.assign(input, limit);
        } else if (limit) {
            input.limit = limit;
        }
        return await callNow({ tool: "readChat", input: input });
    };

    globalThis.readSkill = async function(name, options) {
        const input = Object.assign(name ? { name: String(name) } : {}, options || {});
        return await callNow({ tool: "readSkill", input: input });
    };

    globalThis.writePlan = async function(arg1, arg2) {
        let input = {};
        if (typeof arg1 === "object" && arg1 !== null) {
            input = arg1;
        } else {
            input = { name: String(arg1 || ""), content: String(arg2 || "") };
        }
        return await callNow({ tool: "writePlan", input: input });
    };

    globalThis.requestFullAccess = async function(reason) {
        let input = {};
        if (typeof reason === "object" && reason !== null) {
            input = reason;
        } else {
            input = { reason: String(reason || "") };
        }
        return await callNow({ tool: "requestFullAccess", input: input });
    };

    globalThis.ask = async function(question, options, isMultiSelect) {
        let input = {};
        if (typeof question === "object" && question !== null) {
            input = question;
        } else {
            input = { question: String(question || "") };
            if (Array.isArray(options)) {
                input.options = options.map(String);
            } else if (options && typeof options === "object") {
                Object.assign(input, options);
            }
            if (isMultiSelect) {
                input.isMultiSelect = true;
            }
        }
        return await callNow({ tool: "ask", input: input });
    };

    globalThis.askMany = async function(questions) {
        const input = Array.isArray(questions) ? { questions: questions } : (questions || {});
        return await callNow({ tool: "askMany", input: input });
    };

    // Bridge calls return plain values, so models that write
    // mcp.servers().catch(...) hit "catch is not a function". Give object
    // results hidden catch/finally; primitives cannot carry them.
    function soften(v) {
        if (v && typeof v === "object" && typeof v.then !== "function" && typeof v.catch !== "function") {
            try {
                Object.defineProperty(v, "catch", { value: function() { return Promise.resolve(this); }, enumerable: false });
                Object.defineProperty(v, "finally", { value: function(fn) { if (typeof fn === "function") fn(); return Promise.resolve(this); }, enumerable: false });
            } catch (_) {}
        }
        return v;
    }

    // Generic subkernel proxy factory for kernel-backed capabilities (browser, console, cua)
    // toolName is the harness tool behind the object, when it is named otherwise.
    function makeSubkernelProxy(rootName, directCaller, toolName) {
        function createTarget(path) {
            const callable = function(...args) {
                if (path.length === 0 && directCaller) {
                    return directCaller(...args);
                }
                const argStr = args.length > 0 ? JSON.stringify(args[0]) : "{}";
                const expr = "return await " + rootName + (path.length > 0 ? "." + path.join(".") : "") + "(" + argStr + ");";
                const dotted = rootName + "." + path.join(".");
                try {
                    return soften(callNow({ tool: toolName || rootName, input: { code: expr }, method: path.join("."), args: args.length > 0 ? args[0] : null }));
                } catch (e) {
                    const msg = String((e && e.message) || e);
                    if (msg.indexOf(dotted + " is not a function") >= 0) {
                        throw new Error(msg + "\n" + dotted + " is a namespace, not a method: call one of its methods (for example " + dotted + ".list()) or look them up with " + rootName + ".help({query: \"" + path[path.length - 1] + "\"}).");
                    }
                    throw e;
                }
            };
            return new Proxy(callable, {
                get(target, prop) {
                    if (typeof prop === "symbol" || prop === "then" || prop === "toJSON" || prop === "constructor") {
                        return undefined;
                    }
                    return createTarget(path.concat(String(prop)));
                }
            });
        }
        return createTarget([]);
    }

    // browser capability
    globalThis.browser = makeSubkernelProxy("browser", function(codeOrOpts) {
        const code = typeof codeOrOpts === "string" ? codeOrOpts : (codeOrOpts && codeOrOpts.code ? codeOrOpts.code : String(codeOrOpts));
        return callNow({ tool: "browser", input: { code: code } });
    });

    // sim capability: drives simulators and emulators.
    globalThis.sim = makeSubkernelProxy("sim", function(codeOrOpts) {
        const code = typeof codeOrOpts === "string" ? codeOrOpts : (codeOrOpts && codeOrOpts.code ? codeOrOpts.code : String(codeOrOpts));
        return callNow({ tool: "sim", input: { code: code } });
    });

    // github capability: dynamically proxies github.pr.<method>() into the kernel.
    globalThis.github = makeSubkernelProxy("github", function(codeOrOpts) {
        const code = typeof codeOrOpts === "string" ? codeOrOpts : (codeOrOpts && codeOrOpts.code ? codeOrOpts.code : String(codeOrOpts));
        return callNow({ tool: "github", input: { code: code } });
    });

    // cua capability: the object inside the computer tool.
    globalThis.computer = function(codeOrOpts) {
        const code = typeof codeOrOpts === "string" ? codeOrOpts : (codeOrOpts && codeOrOpts.code ? codeOrOpts.code : String(codeOrOpts));
        return callNow({ tool: "computer", input: { code: code } });
    };
    globalThis.cua = makeSubkernelProxy("cua", globalThis.computer, "computer");

    // console desktop control plane: dynamically proxies any console.<path>() method
    // while preserving standard console.log and console.print intact.
    if (globalThis.console) {
        const originalLog = globalThis.console.log || globalThis.print;
        const consoleSubkernel = makeSubkernelProxy("console", function(codeOrOpts) {
            const code = typeof codeOrOpts === "string" ? codeOrOpts : (codeOrOpts && codeOrOpts.code ? codeOrOpts.code : String(codeOrOpts));
            return callNow({ tool: "console", input: { code: code } });
        });
        globalThis.console = new Proxy(consoleSubkernel, {
            get(target, prop) {
                if (prop === "log" || prop === "print") {
                    return originalLog;
                }
                return target[prop];
            }
        });
    }

    // MCP namespace: method bridge installed under __harness.mcp.
    globalThis.mcp = new Proxy(bridge.mcp, {
        get(target, prop, receiver) {
            const v = Reflect.get(target, prop, receiver);
            if (typeof v !== "function") return v;
            return function(...args) {
                flushQueue();
                return soften(v.apply(target, args));
            };
        }
    });

    // Builtin docs: help({query, group}) searches, describe(name) shows one.
    globalThis.help = async function(args) {
        if (typeof args === "string") args = { query: args };
        return await bridge.help(args || {});
    };
    globalThis.describe = async function(name) {
        if (typeof name === "string") name = { name: name };
        return await bridge.describe(name || {});
    };

    globalThis.searchTools = async function(query) {
        return await bridge.searchTools({ query: String(query || "") });
    };

    globalThis.listTools = async function() {
        return await bridge.searchTools({ query: "" });
    };

    globalThis.describeTool = async function(name) {
        return await bridge.describeTool({ name: String(name) });
    };

    // Background bash jobs: bashJob("output"|"kill"|"list", jobId, [opts])
    globalThis.bashJob = async function(action, jobId, opts) {
        const input = typeof action === "object" && action !== null
            ? action
            : Object.assign({ action: String(action) }, jobId ? { jobId: String(jobId) } : {}, opts || {});
        return textOf(await callNow({ tool: "bashJob", input: input }));
    };

    globalThis.spawnContext = async function(args) {
        return await callNow({ tool: "subagent", input: args || {} });
    };

    globalThis.store = async function(key, val) {
        return await bridge.store({ key: String(key), value: val });
    };

    globalThis.load = async function(key) {
        return await bridge.load({ key: String(key) });
    };

    globalThis.log = function(...args) {
        if (typeof print === "function") {
            print(...args);
        }
    };

    // Command runner: $(cmd) or tagged template. Interpolated values are
    // shell-quoted; use the $("...") string form to splice raw shell.
    function shellQuote(v) {
        if (Array.isArray(v)) return v.map(shellQuote).join(" ");
        const s = String(v);
        if (/^[A-Za-z0-9_\/.:=@%+,-]+$/.test(s)) return s;
        return "'" + s.replace(/'/g, "'\\''") + "'";
    }

    function buildCmd(strings, values) {
        if (Array.isArray(strings)) {
            // .raw: a cooked string turns an invalid escape like \1 into undefined.
            const parts = strings.raw || strings;
            let res = "";
            for (let i = 0; i < parts.length; i++) {
                res += parts[i];
                if (i < values.length) {
                    res += shellQuote(values[i]);
                }
            }
            return res;
        }
        return String(strings);
    }

    // Error text keeps the end of long output, where commands print failures.
    function lastChars(text, max) {
        return text.length > max ? "[... start omitted ...]\n" + text.slice(-max) : text;
    }

    function commandResult(cmd, data, durationMs) {
        // Only the final newline goes, as in shell command substitution:
        // leading spaces are data in output such as git status --porcelain.
        const stdout = data.stdout.replace(/\r?\n$/, "");
        const stderr = data.stderr.replace(/\r?\n$/, "");
        return {
            code: data.exitCode,
            exitCode: data.exitCode,
            stdout: stdout,
            stderr: stderr,
            ok: data.exitCode === 0,
            truncated: Boolean(data.truncated),
            spillPath: data.spillPath,
            durationMs: durationMs,
            nothrow() { return this; },
            text() { return stdout; },
            json() {
                if (data.truncated) {
                    throw new Error("Output of " + cmd + " was too large to keep whole, so it cannot be parsed as JSON" + (data.spillPath ? " (the missing start is in " + data.spillPath + ")" : "") + ". Redirect it to a file or narrow the command.");
                }
                return JSON.parse(stdout);
            }
        };
    }

    class CommandPromise {
        constructor(cmd, opts) {
            this.cmd = cmd;
            this.opts = opts || {};
            this._noThrow = false;
            this._promise = null;
            // Commands start when awaited, after onServer has returned.
            this._server = activeServer;
        }

        nothrow() {
            this._noThrow = true;
            return this;
        }

        async _exec() {
            if (!this._promise) {
                this._promise = (async () => {
                    const input = { command: this.cmd };
                    if (this.opts.cwd) input.cwd = String(this.opts.cwd);
                    if (this.opts.env) input.env = this.opts.env;
                    if (this.opts.timeoutMs) input.timeoutMs = this.opts.timeoutMs;
                    if (this.opts.background) input.background = true;

                    const startTime = Date.now();
                    if (this.opts.background) {
                        return textOf(onServer(this._server, () => callNow({ tool: "bash", input: input })));
                    }
                    let data;
                    try {
                        data = await onServer(this._server, () => callTogether({ tool: "bash", input: input, data: true }));
                    } catch (err) {
                        // The command gave no result: refused, cancelled or timed out.
                        if (!this._noThrow) throw err;
                        data = { exitCode: 1, stdout: "", stderr: String((err && err.message) || err) };
                    }
                    if (data.backgrounded) {
                        // Not a failure and not a result, so .nothrow() must not
                        // hide it: a caller would read ok:false as a failed command.
                        const pending = new Error("Still running after " + data.waitedMs + "ms, so there is no result yet: " + this.cmd +
                            "\nIt continues in the background as job " + data.jobId + " and you will be notified when it finishes; do not run it again. To wait longer in the script, pass $({timeoutMs: ...}); for servers and long builds use $({background: true}).");
                        pending.backgrounded = true;
                        pending.jobId = data.jobId;
                        throw pending;
                    }
                    const result = commandResult(this.cmd, data, Date.now() - startTime);
                    if (!result.ok && !this._noThrow) {
                        const output = lastChars(result.stderr || result.stdout, 20000);
                        const failed = new Error("Command failed (exit " + result.exitCode + "): " + this.cmd + (output ? "\n" + output : ""));
                        failed.result = result;
                        throw failed;
                    }
                    return result;
                })();
            }
            return this._promise;
        }

        then(onFulfilled, onRejected) {
            return this._exec().then(onFulfilled, onRejected);
        }

        catch(onRejected) {
            return this._exec().catch(onRejected);
        }

        finally(onFinally) {
            return this._exec().finally(onFinally);
        }

        async text() {
            const res = await this._exec();
            return res.text();
        }

        async json() {
            const res = await this._exec();
            return res.json();
        }
    }

    globalThis.$ = function(first, ...rest) {
        if (typeof first === "object" && !Array.isArray(first) && first !== null) {
            const opts = first;
            return function(strings, ...values) {
                const cmd = buildCmd(strings, values);
                return new CommandPromise(cmd, opts);
            };
        }
        const cmd = buildCmd(first, rest);
        return new CommandPromise(cmd, {});
    };

    // server(name): the builtins above, run on another of the user's servers.
    if (globalThis.__remoteServers) {
        delete globalThis.__remoteServers;
        const names = ["file", "readFile", "fileRaw", "readRaw", "write", "writeFile", "edit", "editFile", "batchWrite",
            "glob", "grep", "list", "listDir", "viewMedia", "bashJob", "computer"];
        const builtins = {};
        for (const name of names) builtins[name] = globalThis[name];
        const run = globalThis.$;
        const objects = { browser: globalThis.browser, cua: globalThis.cua, tools: globalThis.tools };

        // Wraps a namespace so each call made through it goes to the server.
        function bind(server, target) {
            return new Proxy(target, {
                get(t, prop) {
                    const v = t[prop];
                    return typeof v === "function" ? bind(server, v) : v;
                },
                apply(t, self, args) {
                    return onServer(server, () => t(...args));
                }
            });
        }

        globalThis.server = function(name) {
            const server = reqStr(name, "server name");
            const out = {
                name: server,
                $(first, ...rest) {
                    const made = onServer(server, () => run(first, ...rest));
                    if (typeof made !== "function") return made;
                    return (strings, ...values) => onServer(server, () => made(strings, ...values));
                },
                bash(command, opts) {
                    return onServer(server, () => new CommandPromise(reqStr(command, "bash command"), opts));
                },
                async sync(opts) { return onServer(server, () => callNow({ tool: "serverSync", input: Object.assign({}, opts) })); },
                async changes(opts) { return onServer(server, () => callNow({ tool: "serverChanges", input: Object.assign({}, opts) })); },
                async pull(opts) { return onServer(server, () => callNow({ tool: "serverPull", input: Object.assign({}, opts) })); }
            };
            for (const key in builtins) out[key] = (...args) => onServer(server, () => builtins[key](...args));
            for (const key in objects) out[key] = bind(server, objects[key]);
            return out;
        };
    }
})();
`
