import type { AgentHostSeams, Launch, Control } from './seams.mjs';

export interface LaunchRequest {
    readonly harness: 'pi' | 'omp';
    /** Explicit entry for this harness. Omitted for default package discovery. */
    readonly harnessPath?: string;
    readonly bunPath?: string;
    readonly nodePath?: string;
    readonly args: readonly string[];
    /** Overlay for the inherited process environment. Forward without inspecting. */
    readonly env: Readonly<Record<string, string>>;
    readonly cwd: string;
    readonly title: string;
}

declare const terminal: unique symbol;
export interface TerminalLaunch { readonly [terminal]: true }
export interface StartedProcess { readonly effect: 'started'; readonly pid: number }
export interface ProcessEvidence {
    /** Fresh foreground process from the host, never from an harness self-report. */
    readonly pid: number;
    readonly allowDescendants?: boolean;
}
export type Binding<Target> = { target: Target } | (ProcessEvidence & { target?: Target });
/** A failed lookup before any Tab or harness command was issued. */
export interface WorkspaceFailure {
    container: 'Space' | 'Workspace';
    name: string;
    issue: 'not-found' | 'ambiguous' | 'duplicate-id' | 'not-local' | 'unavailable' | 'query-failed';
}
export type LaunchResult<Target = never> = TerminalLaunch | ({ target?: Target } & (
    | { effect: 'not_started'; reason?: WorkspaceFailure | 'placement' | 'ambiguous' | 'unavailable' }
    | ({ effect: 'started' | 'unknown' } & Partial<ProcessEvidence>)
));

export interface AgentHost<Config = Record<string, unknown>, Target = never> {
    validateConfig?(config: Config): boolean | void | Promise<boolean | void>;
    /** Publish the serializable target before starting, or return it with the receipt. */
    launch(request: LaunchRequest, config: Config, bind?: (binding: Binding<Target>) => void):
        LaunchResult<Target> | Promise<LaunchResult<Target>>;
    /** Recheck ownership and scope; true means the effect was observed. */
    focus?(target: Target, config: Config, process?: ProcessEvidence): boolean | Promise<boolean>;
    close?(target: Target, config: Config, process?: ProcessEvidence): boolean | Promise<boolean>;
}

export interface CommandReply {
    stdout: string;
    stderr: string;
    /** Parsed on demand. Invalid JSON is a failed mapping, never a retry. */
    readonly json: unknown;
}
interface HarnessCommand {
    /** Complete command, usable as an argv element or inside a JSON payload. */
    readonly command: readonly string[];
    readonly kind: LaunchRequest['harness'];
    readonly executable: readonly string[];
    readonly args: readonly string[];
}
export interface CommandRequest<Config> extends Omit<LaunchRequest, 'harness' | 'args'> {
    readonly harness: HarnessCommand;
    readonly config: Config;
}
export interface ProcessBinding {
    nonce: string;
    bootstrap: number;
    parent: number;
    pid: number;
    cwd: string;
    origin: Record<string, string>;
}
export interface CommandHost<Config, Target, Prepared = undefined, Checked = true>
    extends AgentHostSeams<Config, Target, Prepared, Checked> {
    launch: Launch<Config, Target, Prepared>;
    focus?: Control<Config, Target, Checked>;
    close?: Control<Config, Target, Checked>;
}
export function defineAgentHost<C = Record<string, unknown>, T = never, P = undefined, Checked = true>(host: CommandHost<C, T, P, Checked>): AgentHost<C, T>;
export function defineAgentHost<Config = Record<string, unknown>, Target = never>(host: AgentHost<Config, Target>): AgentHost<Config, Target>;
/** Return directly from launch. The backend appends request.args and creates the console. */
export function launchInTerminal(request: LaunchRequest, executable: string, prefixArgs?: readonly string[]): TerminalLaunch;
/** Only for the fresh local harness PID obtained from a trusted launch client. */
export function startedProcess(pid: number): StartedProcess;

export interface CommandOptions {
    cwd?: string;
    env?: Readonly<Record<string, string>>;
    timeout?: number;
}
export function runCommand(executable: string, args: readonly string[], options?: CommandOptions): Promise<string>;
export function runJson(executable: string, args: readonly string[], options?: CommandOptions): Promise<unknown>;
