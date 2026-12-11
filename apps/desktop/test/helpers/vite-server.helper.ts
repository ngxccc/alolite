import path from "node:path";

const DESKTOP_ROOT = path.resolve(import.meta.dir, "../..");

export interface ViteTestServer {
  readonly baseUrl: string;
  stop: () => Promise<void>;
}

async function readStreamTail(stream: ReadableStream<Uint8Array> | null): Promise<string> {
  if (!stream) {
    return "";
  }
  try {
    const text = await new Response(stream).text();
    return text.trim().slice(-1500);
  } catch {
    return "";
  }
}

async function waitForServer(
  url: string,
  proc: ReturnType<typeof Bun.spawn>,
  timeoutMs: number,
  getLogs: () => Promise<string>,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  let exitedEarly = false;
  let exitCode: number | null = null;
  void proc.exited.then((code) => {
    exitedEarly = true;
    exitCode = code;
  });

  while (Date.now() < deadline) {
    if (exitedEarly) {
      const logs = await getLogs();
      throw new Error(
        `Vite dev server exited prematurely (code=${String(exitCode)}) before ${url} was ready${logs ? `\n${logs}` : ""}`,
      );
    }
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2_000) });
      if (res.ok) {
        return;
      }
    } catch {
      // Server still starting
    }
    await Bun.sleep(200);
  }
  proc.kill();
  await proc.exited;
  const logs = await getLogs();
  throw new Error(`Timed out waiting for Vite dev server at ${url}${logs ? `\n${logs}` : ""}`);
}

export async function startViteTestServer(port = 4179): Promise<ViteTestServer> {
  const baseUrl = `http://127.0.0.1:${port}`;
  const proc = Bun.spawn(
    [
      "bun",
      "--bun",
      "../../node_modules/.bin/vite",
      "--host",
      "127.0.0.1",
      "--port",
      String(port),
      "--strictPort",
    ],
    {
      cwd: DESKTOP_ROOT,
      stdout: "pipe",
      stderr: "pipe",
    },
  );

  // Drain pipes continuously so the child process never blocks on a full pipe buffer.
  const stdoutDone = readStreamTail(proc.stdout);
  const stderrDone = readStreamTail(proc.stderr);
  const getLogs = async () => {
    const [out, err] = await Promise.all([stdoutDone, stderrDone]);
    return [out && `stdout:\n${out}`, err && `stderr:\n${err}`].filter(Boolean).join("\n");
  };

  try {
    await waitForServer(baseUrl, proc, 30_000, getLogs);
  } catch (err) {
    proc.kill();
    await proc.exited;
    throw err;
  }

  return {
    baseUrl,
    stop: async () => {
      proc.kill();
      await proc.exited;
    },
  };
}
