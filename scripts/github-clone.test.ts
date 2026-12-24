import { expect, test } from "bun:test";
import { randomInt } from "node:crypto";
import { copyFile, link, lstat, mkdir, mkdtemp, realpath, rm } from "node:fs/promises";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

// An isolated executable supplies Git's pipe bytes without using a repository or SSH.
const gitFixture = `
function emit(pipe, data) {
  const { promise, resolve, reject } = Promise.withResolvers();
  pipe.write(data, error => error ? reject(error) : resolve());
  return promise;
}
async function waitForParent(path) {
  const release = Bun.file(path);
  const deadline = Date.now() + 5_000;
  while (!await release.exists()) {
    if (Date.now() >= deadline) process.exit(98);
    // Poll a file written by the real reader; the elapsed time is only a dead-child guard.
    await Bun.sleep(5);
  }
}
const [out, err] = [process.stdout, process.stderr];
const args = process.argv.slice(2);
const clone = args.includes("clone");
const target = clone ? args.at(-1) : args[args.indexOf("-C") + 1];
if (clone) {
  if (!args.includes("--progress") || err.isTTY) process.exit(97);
  await emit(out, "clone out 1\\r");
  await emit(err, Buffer.concat([Buffer.from("clone err 1\\r"), Buffer.from([0xe9, 0x9b])]));
  await waitForParent(target + ".first");
  await emit(out, "\\nclone out 2\\r");
  await waitForParent(target + ".second");
  await emit(err, Buffer.concat([Buffer.from([0xaa]), Buffer.from("\\rclone err 2\\r\\n")]));
  if (target.endsWith("failure")) {
    await waitForParent(target + ".third");
    await emit(out, "a".repeat(65_536) + "\\r\\nend-out\\r");
    await waitForParent(target + ".fourth");
    await emit(err, "b".repeat(65_536) + "\\rend-err\\r\\n");
    process.exit(6);
  }
} else {
  await emit(err, "quiet validation diagnostic\\n");
  if (args.includes("--show-toplevel")) await emit(out, target + "\\n");
  else if (args.includes("--get-all")) await emit(out, "git@github.com:local/success.git\\n");
  else if (args.includes("--verify")) await emit(out, "0123456789012345678901234567890123456789\\n");
  else if (args.includes("--is-shallow-repository")) await emit(out, "true\\n");
  else process.exit(99);
}
`;

// Exercise the public script result and the actual inherited fd 2, with an explicit Bun exit.
const entry = pathToFileURL(resolve(import.meta.dir, "../meta-data/scripts/github-clone.ts")).href;
const runClone = `
import clone from ${JSON.stringify(entry)};
const [parent, repo, proxy] = process.argv.slice(2);
const materialPath = parent + "/" + repo + ".json";
const url = parent + "/url.txt";
const directory = parent + "/directory.txt";
await Bun.write(url, "https://github.com/local/" + repo);
await Bun.write(directory, parent);
const result = await clone({
  ...(proxy === undefined ? {} : { proxy: JSON.parse(proxy) }),
  inputs: [{ id: "parent_directory", path: directory }, { id: "github_url", path: url }],
  outputRule: [{ id: "cloned_repository" }],
  async host(operation, args) {
    if (operation === "read_text") return Bun.file(args.path).text();
    if (operation !== "material") throw new Error("unexpected host operation");
    await Bun.write(materialPath, JSON.stringify(args.document));
    return { id: args.id, path: materialPath };
  },
});
const { promise, resolve, reject } = Promise.withResolvers();
process.stdout.write(JSON.stringify(result), error => error ? reject(error) : resolve());
await promise;
process.exit(0);
`;

function startClone(wrapper: string, root: string, repo: string, env: NodeJS.ProcessEnv, proxy?: string | null) {
  const args = [process.execPath, wrapper, root, repo];
  if (proxy !== undefined) args.push(JSON.stringify(proxy));
  return Bun.spawn(args, { cwd: root, env, stdin: "ignore", stdout: "pipe", stderr: "pipe", signal: AbortSignal.timeout(15_000) });
}

async function cloneResult(child: Bun.Subprocess<"ignore", "pipe", "pipe">) {
  const [exit, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  if (exit !== 0) throw new Error(`Clone script exited ${exit}: ${stderr}`);
  return JSON.parse(stdout);
}

test.skipIf(process.platform !== "win32")("Git clone pipes stream live without polluting results, validation output or failure tails", async () => {
  const root = await mkdtemp(join(await realpath(tmpdir()), "github-clone-仓库-"));
  try {
    const fixture = join(root, "fixture.ts");
    const wrapper = join(root, "run-clone.ts");
    const git = join(root, "git.exe");
    await Promise.all([Bun.write(fixture, gitFixture), Bun.write(wrapper, runClone)]);
    const build = Bun.spawnSync([process.execPath, "build", "--compile", fixture, "--outfile", git], { cwd: root, timeout: 45_000 });
    if (build.exitCode !== 0) throw new Error(build.stderr.toString());
    // Only the fixture is reachable through this PATH; no real Git or SSH can run.
    await link(git, join(root, "ssh.exe"));
    const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toUpperCase() !== "PATH"));
    env.PATH = root;

    async function run(repo: string, proxy?: null) {
      const child = startClone(wrapper, root, repo, env, proxy);
      const gates = [
        { marker: "clone err 1\n", name: "first" },
        { marker: "clone out 2\n", name: "second" },
        ...(repo === "failure" ? [{ marker: "clone err 2\n", name: "third" }, { marker: "end-out\n", name: "fourth" }] : []),
      ];
      let display = "";
      let gate = 0;
      const result = new Response(child.stdout).text();
      const readLogs = (async () => {
        for await (const chunk of child.stderr.pipeThrough(new TextDecoderStream())) {
          display += chunk;
          const next = gates[gate];
          if (next && display.includes("clone out 1\n") && display.includes(next.marker)) {
            await Bun.write(join(root, `${repo}.${next.name}`), "ready");
            gate++;
          }
        }
      })();
      const [exit, stdout] = await Promise.all([child.exited, result, readLogs]);
      expect(exit).toBe(0);
      expect(gate).toBe(gates.length);
      // Cross-pipe ordering is unspecified; each pipe must keep its own order and bytes.
      expect(display).toContain("clone out 1\n");
      expect(display).toContain("clone out 2\n");
      expect(display).toContain("clone err 1\n");
      expect(display).toContain("雪\nclone err 2\n");
      expect(display).not.toMatch(/[\r\uFFFD]|\n\n|quiet validation diagnostic|git@github\.com:local\/success\.git/);
      return { result: JSON.parse(stdout), display };
    }

    const success = await run("success");
    expect(success.result).toEqual({ status: "success", outputs: [{ id: "cloned_repository", path: root + "/success.json" }] });
    expect(await Bun.file(join(root, "success.json")).json()).toMatchObject({
      repository_id: "local/success", parent_directory: root, repository_directory: join(root, "success"),
    });
    expect(success.display.trimEnd().split("\n").sort()).toEqual(["clone err 1", "clone err 2", "clone out 1", "clone out 2", "雪"].sort());
    const failure = await run("failure", null);
    expect(failure.result).toMatchObject({ status: "failure", outputs: [], failure: { stage: "clone", code: "git-failed", details: {
      exit_code: 6, signal: null,
      stdout_tail: "a".repeat(65_526) + "\r\nend-out\r", stderr_tail: "b".repeat(65_526) + "\rend-err\r\n",
    } } });
    expect(failure.display).toContain("\nend-out\n");
    expect(failure.display).toContain("\nend-err\n");

    for (const proxy of [
      "https://127.0.0.1:10808", "http://127.0.0.1", "http://127.0.0.1:65536",
      "http://256.0.0.1:10808", "http://[::1]:10808", "http://user@127.0.0.1:10808",
      "http://127.0.0.1:10808/extra", "http://127.0.0.1:10808?", "http://127.0.0.1:10808#",
      "http://127.0.0.1%22:10808", "http://127.0.0.1:10808\r\n",
    ]) {
      expect(await cloneResult(startClone(wrapper, root, "invalid", env, proxy)), proxy).toMatchObject({
        status: "failure", outputs: [], failure: { stage: "validate", code: "invalid-proxy", effects: { target_directory_created: false } },
      });
    }
    await expect(lstat(join(root, "invalid"))).rejects.toHaveProperty("code", "ENOENT");
    expect(await cloneResult(startClone(wrapper, root, "missing-connector", env, "http://127.0.0.1:10808"))).toMatchObject({
      status: "failure", outputs: [], failure: { stage: "preflight", code: "proxy-connector-unavailable", effects: { target_directory_created: false } },
    });
    await expect(lstat(join(root, "missing-connector"))).rejects.toHaveProperty("code", "ENOENT");
  } finally {
    await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 });
  }
}, 80_000);

async function listenLocal(server: Server): Promise<number> {
  // Windows owned-native tests bind an explicit high loopback port.
  for (let attempts = 0; ; attempts++) {
    const port = randomInt(49_152, 65_536);
    const { promise, resolve, reject } = Promise.withResolvers<void>();
    server.once("error", reject).listen(port, "127.0.0.1", resolve);
    try {
      await promise;
      return port;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EADDRINUSE" || attempts >= 4) throw error;
    } finally {
      server.off("error", reject);
    }
  }
}

test.skipIf(process.platform !== "win32")("Git and SSH use the selected proxy and never retry directly after refusal", async () => {
  const git = Bun.which("git");
  const ssh = Bun.which("ssh");
  const connector = git && Bun.which(resolve(dirname(git), "../mingw64/bin/connect.exe"));
  if (!git || !ssh || !connector) throw new Error("This test requires Git for Windows with bundled connect.exe and OpenSSH.");
  const root = await mkdtemp(join(await realpath(tmpdir()), "github-clone-proxy-test-"));
  const sockets = new Set<Socket>();
  const requests: Buffer[] = [];
  let directConnections = 0, proxyConnections = 0;
  let acceptTunnel = false;
  const sshBanners: string[] = [];
  const direct = createServer(socket => { directConnections++; socket.end(); });
  const proxy = createServer(socket => {
    proxyConnections++;
    let pending = Buffer.alloc(0);
    let greeting = false, tunneled = false;
    socket.on("data", chunk => {
      pending = Buffer.concat([pending, chunk]);
      if (tunneled) {
        const end = pending.indexOf("\r\n");
        if (end !== -1 && pending.length >= end + 8) {
          const packet = pending.subarray(end + 2);
          if (packet.length < packet.readUInt32BE(0) + 4) return;
          sshBanners.push(pending.subarray(0, end).toString());
          expect(packet[5]).toBe(20); // SSH_MSG_KEXINIT requires receiving the server banner.
          socket.end();
        }
        return;
      }
      if (greeting || pending[0] === 5) {
        if (!greeting) {
          if (pending.length < 2 || pending.length < 2 + pending[1]) return;
          const length = 2 + pending[1];
          requests.push(pending.subarray(0, length));
          pending = pending.subarray(length);
          greeting = true;
          socket.write(Buffer.from([5, 0]));
        }
        if (pending.length < 5) return;
        const length = pending[3] === 3 ? pending[4] + 7 : pending[3] === 1 ? 10 : 22;
        if (pending.length < length) return;
        requests.push(pending);
        socket.end(Buffer.from([5, 2, 0, 1, 0, 0, 0, 0, 0, 0])); // Connection not allowed.
      } else if (pending.includes("\r\n\r\n")) {
        requests.push(pending);
        if (acceptTunnel && pending.equals(Buffer.from("CONNECT ssh.github.com:443 HTTP/1.0\r\n\r\n"))) {
          tunneled = true;
          pending = Buffer.alloc(0);
          socket.write("HTTP/1.0 200 Connection established\r\n\r\nSSH-2.0-owned-proxy-fixture\r\n");
        } else {
          socket.end("HTTP/1.0 403 Forbidden\r\n\r\n");
        }
      }
    });
  });
  for (const server of [proxy, direct]) {
    server.on("connection", socket => {
      sockets.add(socket);
      socket.once("close", () => sockets.delete(socket));
      socket.on("error", () => socket.destroy());
      socket.setTimeout(3_000, () => socket.destroy());
    });
  }
  try {
    const [proxyPort, directPort] = await Promise.all([listenLocal(proxy), listenLocal(direct)]);
    const wrapper = join(root, "run-clone.ts");
    const launchSource = join(root, "ssh-launcher.ts");
    const sshConfig = join(root, "owned ssh config");
    const launchDir = join(root, "ssh bin");
    const connectorDir = join(root, "proxy %p ' bin");
    await Promise.all([mkdir(launchDir), mkdir(connectorDir)]);
    // Only inject an isolated config; Git uses real OpenSSH for the transport and its stdio.
    await Promise.all([
      Bun.write(wrapper, runClone),
      Bun.write(launchSource, `const child = Bun.spawn([${JSON.stringify(ssh)}, "-F", ${JSON.stringify(sshConfig)}, ...process.argv.slice(2)], {
  stdin: "inherit", stdout: "inherit", stderr: "inherit", signal: AbortSignal.timeout(5_000),
});
process.exit(await child.exited);`),
      Bun.write(sshConfig, `Host github.com
  HostName 127.0.0.1
  Port ${directPort}
Host *
  ConnectTimeout 2
  IdentityFile none
  IdentityAgent none
  UserKnownHostsFile none
  GlobalKnownHostsFile none
`),
      copyFile(connector, join(connectorDir, "connect.exe")),
    ]);
    const build = Bun.spawnSync([process.execPath, "build", "--compile", launchSource, "--outfile", join(launchDir, "ssh.exe")], {
      cwd: root, timeout: 45_000,
    });
    if (build.exitCode !== 0) throw new Error(build.stderr.toString());
    const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(?:PATH|(?:CONNECT|HTTP|SOCKS[45]?)_DIRECT)$/i.test(name)));
    env.PATH = `${launchDir};${dirname(git)}`;
    for (const source of ["CONNECT", "HTTP", "SOCKS", "SOCKS4", "SOCKS5"]) env[`${source}_DIRECT`] = "127.0.0.1";

    const failedClone = { status: "failure", outputs: [], failure: {
      stage: "clone", code: "git-failed", effects: { target_directory_created: true, clone: "failed", material: "not_attempted" },
    } };
    const directResult = await cloneResult(startClone(wrapper, root, "no-proxy", env));
    expect(directResult).toMatchObject(failedClone);
    expect(directConnections, JSON.stringify(directResult)).toBe(1);
    expect(proxyConnections).toBe(0);

    expect(await cloneResult(startClone(wrapper, root, "numeric-destination", env, `http://127.0.0.1:${proxyPort}`))).toMatchObject({
      status: "failure", outputs: [], failure: { stage: "preflight", code: "unsupported-proxy-destination", effects: { target_directory_created: false } },
    });
    expect(directConnections).toBe(1);
    expect(proxyConnections).toBe(0);

    // Configured proxies must override a conflicting SSH jump without changing the user's file.
    await Bun.write(sshConfig, (await Bun.file(sshConfig).text()).replace("HostName 127.0.0.1", "HostName github.com").replace("Host *", `  ProxyJump 127.0.0.1:${directPort}\nHost *`));
    // HTTP finds Git's bundled connector. SOCKS uses PATH, with a literal %p in the executable path.
    expect(await cloneResult(startClone(wrapper, root, "http-proxy", env, `HTTP://127.0.0.1:${proxyPort}/`))).toMatchObject(failedClone);
    expect(requests.splice(0)).toEqual([Buffer.from(`CONNECT github.com:${directPort} HTTP/1.0\r\n\r\n`)]);
    expect(proxyConnections).toBe(1);
    expect(directConnections).toBe(1);

    await Bun.write(sshConfig, (await Bun.file(sshConfig).text()).replace("HostName github.com", "HostName ssh.github.com").replace(`Port ${directPort}`, "Port 443"));
    acceptTunnel = true;
    const tunneledResult = await cloneResult(startClone(wrapper, root, "https-port-ssh", env, `http://127.0.0.1:${proxyPort}`));
    // The owned peer closes before key exchange; no authentication or repository access is attempted.
    expect(tunneledResult).toMatchObject(failedClone);
    expect(requests.splice(0)).toEqual([Buffer.from("CONNECT ssh.github.com:443 HTTP/1.0\r\n\r\n")]);
    expect(sshBanners, JSON.stringify(tunneledResult)).toEqual([expect.stringMatching(/^SSH-2\.0-OpenSSH/)]);
    expect(proxyConnections).toBe(2);
    expect(directConnections).toBe(1);
    acceptTunnel = false;

    env.PATH = `${connectorDir};${env.PATH}`;
    const connectRequest = Buffer.concat([Buffer.from([5, 1, 0, 3, 14]), Buffer.from("ssh.github.com"), Buffer.from([1, 187])]);
    for (const [index, scheme] of ["socks5", "socks5h"].entries()) {
      expect(await cloneResult(startClone(wrapper, root, `${scheme}-proxy`, env, `${scheme}://127.0.0.1:${proxyPort}`))).toMatchObject(failedClone);
      expect(requests.splice(0)).toEqual([Buffer.from([5, 1, 0]), connectRequest]);
      expect(proxyConnections).toBe(index + 3);
      expect(directConnections).toBe(1);
    }
  } finally {
    for (const socket of sockets) socket.destroy();
    await Promise.all([proxy, direct].map(server => {
      const { promise, resolve } = Promise.withResolvers<void>();
      server.close(() => resolve());
      return promise;
    }));
    await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 });
  }
}, 80_000);
