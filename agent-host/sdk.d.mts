export interface LaunchRequest {
    readonly agent: 'pi' | 'omp';
    readonly args: readonly string[];
    /** Overlay for the inherited process environment. Forward without inspecting. */
    readonly env: Readonly<Record<string, string>>;
    readonly cwd: string;
    readonly title: string;
}

declare const terminal: unique symbol;
export interface TerminalLaunch { readonly [terminal]: true }
export interface StartedProcess { readonly effect: 'started'; readonly pid: number }
export type LaunchResult = TerminalLaunch | StartedProcess | { effect: 'not_started' | 'unknown' };

export interface AgentHost<Config = Record<string, unknown>> {
    validateConfig?(config: Config): boolean | void | Promise<boolean | void>;
    launch(request: LaunchRequest, config: Config): LaunchResult | Promise<LaunchResult>;
}

export function defineAgentHost<Config = Record<string, unknown>>(host: AgentHost<Config>): AgentHost<Config>;
/** Return directly from launch. The backend appends request.args and creates the console. */
export function launchInTerminal(request: LaunchRequest, executable: string, prefixArgs?: readonly string[]): TerminalLaunch;
/** Only for the fresh local agent PID obtained from a trusted launch client. */
export function startedProcess(pid: number): StartedProcess;

export interface CommandOptions {
    cwd?: string;
    env?: Readonly<Record<string, string>>;
    timeout?: number;
}
export function runCommand(executable: string, args: readonly string[], options?: CommandOptions): Promise<string>;
export function runJson(executable: string, args: readonly string[], options?: CommandOptions): Promise<unknown>;
