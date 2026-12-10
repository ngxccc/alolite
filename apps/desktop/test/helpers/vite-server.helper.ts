import path from "node:path";

const DESKTOP_ROOT = path.resolve(import.meta.dir, "../..");

export interface ViteTestServer {
  readonly baseUrl: string;
  stop: () => void;
}

async function waitForServer(url: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url);
      if (res.ok) {
        return;
      }
    } catch {
      // Server still starting
    }
    await Bun.sleep(200);
  }
  throw new Error(`Timed out waiting for Vite dev server at ${url}`);
}

export async function startViteTestServer(port = 4179): Promise<ViteTestServer> {
  const baseUrl = `http://127.0.0.1:${port}`;
  const proc = Bun.spawn(
    ["bun", "--bun", "../../node_modules/.bin/vite", "--host", "127.0.0.1", "--port", String(port)],
    {
      cwd: DESKTOP_ROOT,
      stdout: "pipe",
      stderr: "pipe",
    },
  );

  try {
    await waitForServer(baseUrl, 20_000);
  } catch (err) {
    proc.kill();
    throw err;
  }

  return {
    baseUrl,
    stop: () => {
      proc.kill();
    },
  };
}
