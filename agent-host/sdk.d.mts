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
export type LaunchResult<Target = never> = TerminalLaunch
    | { effect: 'started' | 'unknown'; pid?: number; allowDescendants?: boolean; target?: Target }
    | { effect: 'not_started'; reason?: 'placement' | 'ambiguous' | 'unavailable'; target?: Target };

export interface AgentHost<Config = Record<string, unknown>, Target = never> {
    validateConfig?(config: Config): boolean | void | Promise<boolean | void>;
    launch(request: LaunchRequest, config: Config): LaunchResult<Target> | Promise<LaunchResult<Target>>;
    focus?(target: Target, config: Config): Promise<boolean>;
    close?(target: Target, config: Config): Promise<boolean>;
}

export function defineAgentHost<Config = Record<string, unknown>, Target = never>(host: AgentHost<Config, Target>): AgentHost<Config, Target>;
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
