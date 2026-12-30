import { AssistService } from "./services/assist.ts";
import { DraftService } from "./services/drafts.ts";
import { AutomationService } from "./services/automation.ts";
import { EventsService } from "./services/events.ts";
import { FsService } from "./services/fs.ts";
import { GitService } from "./services/git.ts";
import { McpService } from "./services/mcp.ts";
import { PromptService } from "./services/prompt.ts";
import { ProjectService } from "./services/project.ts";
import { ProviderService } from "./services/provider.ts";
import { RunService } from "./services/run.ts";
import { SessionService } from "./services/session.ts";
import { SttService } from "./services/stt.ts";
import { TerminalService } from "./services/terminal.ts";
import { UsageService } from "./services/usage.ts";
import { type TokenSource, Transport } from "./transport.ts";

/** Every service of one server. A changed address gets a new client; this one never moves. */
export class ServerClient {
	readonly url: string;
	readonly sessions: SessionService;
	readonly runs: RunService;
	readonly events: EventsService;
	readonly providers: ProviderService;
	readonly projects: ProjectService;
	readonly prompts: PromptService;
	readonly assist: AssistService;
	readonly drafts: DraftService;
	readonly usage: UsageService;
	readonly automation: AutomationService;
	readonly stt: SttService;
	readonly fs: FsService;
	readonly git: GitService;
	readonly mcp: McpService;
	readonly terminals: TerminalService;

	constructor(url: string, tokens: TokenSource) {
		const http = new Transport(url, tokens);
		this.url = url;
		this.sessions = new SessionService(http);
		this.runs = new RunService(http);
		this.events = new EventsService(http);
		this.providers = new ProviderService(http);
		this.projects = new ProjectService(http);
		this.prompts = new PromptService(http);
		this.assist = new AssistService(http);
		this.drafts = new DraftService(http);
		this.usage = new UsageService(http);
		this.automation = new AutomationService(http);
		this.stt = new SttService(http);
		this.fs = new FsService(http);
		this.git = new GitService(http);
		this.mcp = new McpService(http);
		this.terminals = new TerminalService(http);
	}
}
