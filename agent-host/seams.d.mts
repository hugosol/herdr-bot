import type {
    AgentHost, Binding, CommandOptions, CommandReply, CommandRequest, LaunchResult, ProcessBinding, ProcessEvidence, TerminalLaunch,
} from './sdk.mjs';

/** 每个宿主按需提供步骤。入口组合为完整操作时，launch 及各已声明操作的 command 必填。 */
export interface AgentHostSeams<Config = Record<string, unknown>, Target = never, Prepared = undefined, Checked = true> {
    validateConfig?: AgentHost<Config, Target>['validateConfig'];
    launch?: Partial<Launch<Config, Target, Prepared>>;
    focus?: Partial<Control<Config, Target, Checked>>;
    close?: Partial<Control<Config, Target, Checked>>;
}

export interface Launch<C, T, P> {
    /** Variables the terminal must supply to the bootstrap before it starts the harness. */
    captureEnv?: readonly string[];
    prepare?(input: CommandRequest<C> & { bind?: (binding: Binding<T>) => void }): MaybePromise<{ prepared: P } | Rejected<T>>;
    command(input: Operation<C, T, P>): MaybePromise<Command | TerminalCommand>;
    /** Runs while the CLI is in flight. A rejected receipt does not imply the harness failed to start. */
    observe?(input: Operation<C, T, P> & {
        receipt: Promise<Exclude<LaunchResult<T>, TerminalLaunch>>;
        binding?: () => Promise<ProcessBinding | undefined>;
    }): Promise<LaunchResult<T>>;
    map?(reply: CommandReply, input: Operation<C, T, P>): MaybePromise<Mapped<T> | Rejected<T>>;
}
type ControlInput<C, T> = { config: C; target: T; evidence?: ProcessEvidence };
/** focus 和 close 使用同一组步骤，分别实现。 */
export interface Control<C, T, Checked> {
    verify?(input: ControlInput<C, T>): MaybePromise<Checked | false>;
    command(input: ControlInput<C, T>): MaybePromise<Command>;
    map?(reply: CommandReply, input: ControlInput<C, T>): MaybePromise<boolean>;
    confirm?(input: ControlInput<C, T> & { checked: Checked }): MaybePromise<boolean>;
}

type MaybePromise<T> = T | Promise<T>;
type Argv = readonly (string | readonly string[])[];
/** An array runs in the requested cwd. Use the object form for an independent control CLI. */
type Command = Argv | { argv: Argv; options?: CommandOptions & { terminal?: false } };
/** 程序绝对路径和前置参数。后端在独立控制台启动，沿用请求的目录、环境和 harness 参数。 */
type TerminalCommand = {
    argv: readonly string[];
    options: { terminal: true; cwd?: never; env?: never; timeout?: never };
};
type Rejected<T> = Extract<LaunchResult<T>, { effect: 'not_started' }>;
type Mapped<T> = { target?: T; effect?: 'started' | 'unknown'; pid?: number; allowDescendants?: boolean };
type Operation<C, T, P> = CommandRequest<C> & { prepared: P; bind?: (binding: Binding<T>) => void };
