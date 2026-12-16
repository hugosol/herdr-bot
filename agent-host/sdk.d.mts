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
export interface ProcessEvidence {
    /** Fresh foreground process from the host, never from an agent self-report. */
    readonly pid: number;
    readonly allowDescendants?: boolean;
}
export type Binding<Target> = { target: Target } | (ProcessEvidence & { target?: Target });
export type LaunchResult<Target = never> = TerminalLaunch | ({ target?: Target } & (
    | { effect: 'not_started'; reason?: 'placement' | 'ambiguous' | 'unavailable' }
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

type MaybePromise<T> = T | Promise<T>;
type Argv = readonly (string | readonly string[])[];
/** An array runs in the requested cwd. Use the object form for an independent control CLI. */
type Command = Argv | { argv: Argv; options?: CommandOptions };
export interface CommandReply {
    stdout: string;
    stderr: string;
    /** Parsed on demand. Invalid JSON is a failed mapping, never a retry. */
    readonly json: unknown;
}
interface AgentCommand {
    /** Complete command, usable as an argv element or inside a JSON payload. */
    readonly command: readonly string[];
    readonly kind: LaunchRequest['agent'];
    readonly executable: readonly string[];
    readonly args: readonly string[];
}
export interface CommandRequest<Config> extends Omit<LaunchRequest, 'agent' | 'args'> {
    readonly agent: AgentCommand;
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
type Rejected<T> = Extract<LaunchResult<T>, { effect: 'not_started' }>;
type Mapped<T> = { target?: T; effect?: 'started' | 'unknown'; pid?: number; allowDescendants?: boolean };
type Operation<C, T, P> = CommandRequest<C> & { prepared: P; bind?: (binding: Binding<T>) => void };
interface Launch<C, T, P> {
    /** Variables the terminal must supply to the bootstrap before it starts the agent. */
    captureEnv?: readonly string[];
    prepare?(input: CommandRequest<C> & { bind?: (binding: Binding<T>) => void }): MaybePromise<{ prepared: P } | Rejected<T>>;
    command(input: Operation<C, T, P>): MaybePromise<Command>;
    map?(reply: CommandReply, input: Operation<C, T, P>): MaybePromise<Mapped<T> | Rejected<T>>;
    /** Runs while the CLI is in flight. A rejected receipt does not imply the agent failed to start. */
    observe?(input: Operation<C, T, P> & {
        receipt: Promise<Mapped<T> | Rejected<T>>;
        binding?: () => Promise<ProcessBinding | undefined>;
    }): Promise<LaunchResult<T>>;
}
type ControlInput<C, T> = { config: C; target: T; evidence?: ProcessEvidence };
interface Control<C, T, Checked> {
    verify?(input: ControlInput<C, T>): MaybePromise<Checked | false>;
    command(input: ControlInput<C, T>): MaybePromise<Command>;
    map?(reply: CommandReply, input: ControlInput<C, T>): MaybePromise<boolean>;
    confirm?(input: ControlInput<C, T> & { checked: Checked }): MaybePromise<boolean>;
}
export interface CommandHost<Config, Target, Prepared = undefined, Checked = true> {
    validateConfig?: AgentHost<Config, Target>['validateConfig'];
    launch: Launch<Config, Target, Prepared>;
    focus?: Control<Config, Target, Checked>;
    close?: Control<Config, Target, Checked>;
}
export function defineAgentHost<C = Record<string, unknown>, T = never, P = undefined, Checked = true>(host: CommandHost<C, T, P, Checked>): AgentHost<C, T>;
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
