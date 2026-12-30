import { afterEach, describe, expect, test } from "bun:test";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const SCRIPT = resolve(import.meta.dir, "install.sh");
const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

function sha256Hex(content: string): string {
  const hasher = new Bun.CryptoHasher("sha256");
  hasher.update(content);
  return hasher.digest("hex");
}

function makeRepoFixture(assetName: string, payload: string, checksumOverride?: string): string {
  const repoDir = makeTempDir("alolite-repo-");
  const digest = checksumOverride ?? sha256Hex(payload);
  writeFileSync(join(repoDir, assetName), payload);
  chmodSync(join(repoDir, assetName), 0o755);
  writeFileSync(join(repoDir, "SHA256SUMS.txt"), `${digest}  ${assetName}\n`);
  return repoDir;
}

function runScript(args: string[], env: Record<string, string> = {}) {
  return Bun.spawnSync(["bash", SCRIPT, ...args], {
    env: {
      PATH: process.env.PATH ?? "/usr/bin:/bin",
      HOME: env.HOME ?? process.env.HOME ?? "/tmp",
      ...env,
    },
    stdout: "pipe",
    stderr: "pipe",
  });
}

afterEach(() => {
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop();
    if (dir) rmSync(dir, { recursive: true, force: true });
  }
});

describe("scripts/install.sh", () => {
  test("prints help and exits zero", () => {
    const res = runScript(["--help"]);
    expect(res.exitCode).toBe(0);
    expect(res.stdout.toString()).toContain("install.sh");
  });

  test("rejects unknown argument and missing --version value", () => {
    const unknown = runScript(["--unknown-flag"]);
    expect(unknown.exitCode).not.toBe(0);
    expect(unknown.stderr.toString()).toContain("Tham số không hợp lệ");

    const missingVer = runScript(["--version"]);
    expect(missingVer.exitCode).not.toBe(0);
    expect(missingVer.stderr.toString()).toContain("--version");
  });

  test("rejects invalid ALOLITE_INSTALL_METHOD", () => {
    const res = runScript([], { ALOLITE_INSTALL_METHOD: "invalid" });
    expect(res.exitCode).not.toBe(0);
    expect(res.stderr.toString()).toContain("ALOLITE_INSTALL_METHOD");
  });

  test("rejects path traversal entries in SHA256SUMS.txt", () => {
    const fakeHome = makeTempDir("alolite-home-");
    const repoDir = makeTempDir("alolite-repo-");
    writeFileSync(join(repoDir, "SHA256SUMS.txt"), `${"a".repeat(64)}  ../evil.AppImage\n`);

    const res = runScript([], {
      HOME: fakeHome,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
    });

    expect(res.exitCode).not.toBe(0);
    expect(existsSync(join(fakeHome, ".local/bin/alolite-desktop"))).toBe(false);
  });

  test("fails cleanly when SHA256SUMS.txt has no matching asset", () => {
    const fakeHome = makeTempDir("alolite-home-");
    const repoDir = makeTempDir("alolite-repo-");
    writeFileSync(join(repoDir, "SHA256SUMS.txt"), `${"a".repeat(64)}  alolite_0.0.0_amd64.deb\n`);

    const res = runScript([], {
      HOME: fakeHome,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
    });

    expect(res.exitCode).not.toBe(0);
    expect(res.stderr.toString()).toContain("Không tìm thấy gói phù hợp");
  });

  test("aborts before installing when SHA-256 verification fails", () => {
    const fakeHome = makeTempDir("alolite-home-");
    const repoDir = makeRepoFixture(
      "alolite-0.0.0-x86_64.AppImage",
      "#!/bin/sh\necho fake\n",
      "0".repeat(64),
    );

    const res = runScript([], {
      HOME: fakeHome,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
    });

    expect(res.exitCode).not.toBe(0);
    expect(existsSync(join(fakeHome, ".local/bin/alolite-desktop"))).toBe(false);
  });

  test("auto-detects AppImage on Arch os-release without ID_LIKE and uninstalls cleanly", () => {
    const fakeHome = makeTempDir("alolite-home-");
    const osReleaseDir = makeTempDir("alolite-os-");
    const osReleaseFile = join(osReleaseDir, "os-release");
    writeFileSync(osReleaseFile, 'NAME="Arch Linux"\nID=arch\n');

    const repoDir = makeRepoFixture(
      "alolite-0.0.0-x86_64.AppImage",
      "#!/bin/sh\necho alolite-test\n",
    );

    const installRes = runScript([], {
      HOME: fakeHome,
      ALOLITE_OS_RELEASE: osReleaseFile,
      ALOLITE_BASE_URL: `file://${repoDir}`,
    });

    expect(installRes.exitCode).toBe(0);

    const installedBin = join(fakeHome, ".local/bin/alolite-desktop");
    const installedDesktop = join(fakeHome, ".local/share/applications/alolite.desktop");
    expect(existsSync(installedBin)).toBe(true);
    expect(existsSync(installedDesktop)).toBe(true);
    expect(readFileSync(installedDesktop, "utf8")).toContain(`Exec=${installedBin}`);

    const uninstallRes = runScript(["--uninstall"], { HOME: fakeHome });
    expect(uninstallRes.exitCode).toBe(0);
    expect(existsSync(installedBin)).toBe(false);
    expect(existsSync(installedDesktop)).toBe(false);
  });

  test("reports alolite-desktop and alolite-mcp (never deleted alolite CLI) after deb and rpm installs", () => {
    const fakeBin = makeTempDir("alolite-bin-");
    mkdirSync(fakeBin, { recursive: true });
    for (const cmd of ["sudo", "apt-get", "dnf"]) {
      const toolPath = join(fakeBin, cmd);
      writeFileSync(toolPath, cmd === "sudo" ? '#!/bin/sh\nexec "$@"\n' : "#!/bin/sh\nexit 0\n");
      chmodSync(toolPath, 0o755);
    }

    const pathWithMock = `${fakeBin}:${process.env.PATH ?? "/usr/bin:/bin"}`;

    const debRepo = makeRepoFixture("alolite_0.2.1_amd64.deb", "fake-deb-payload");
    const debRes = runScript([], {
      PATH: pathWithMock,
      ALOLITE_INSTALL_METHOD: "deb",
      ALOLITE_BASE_URL: `file://${debRepo}`,
    });
    expect(debRes.exitCode).toBe(0);
    const debOut = debRes.stdout.toString();
    expect(debOut).toContain("alolite-desktop");
    expect(debOut).toContain("alolite-mcp");
    expect(debOut).not.toContain("hoặc alolite)");

    const rpmRepo = makeRepoFixture("alolite-0.2.1-1.x86_64.rpm", "fake-rpm-payload");
    const rpmRes = runScript([], {
      PATH: pathWithMock,
      ALOLITE_INSTALL_METHOD: "rpm",
      ALOLITE_BASE_URL: `file://${rpmRepo}`,
    });
    expect(rpmRes.exitCode).toBe(0);
    const rpmOut = rpmRes.stdout.toString();
    expect(rpmOut).toContain("alolite-desktop");
    expect(rpmOut).toContain("alolite-mcp");
    expect(rpmOut).not.toContain("hoặc alolite)");
  });

  test("selects x86-64-v3 on modern CPUs and x86-64-v2 on legacy CPUs with dual-profile releases", () => {
    const repoDir = makeTempDir("alolite-dual-repo-");
    const v2Name = "alolite-0.6.4-x86_64-v2.AppImage";
    const v3Name = "alolite-0.6.4-x86_64-v3.AppImage";
    const v2Payload = "#!/bin/sh\necho v2\n";
    const v3Payload = "#!/bin/sh\necho v3\n";
    writeFileSync(join(repoDir, v2Name), v2Payload);
    writeFileSync(join(repoDir, v3Name), v3Payload);
    chmodSync(join(repoDir, v2Name), 0o755);
    chmodSync(join(repoDir, v3Name), 0o755);
    writeFileSync(
      join(repoDir, "SHA256SUMS.txt"),
      `${sha256Hex(v2Payload)}  ${v2Name}\n${sha256Hex(v3Payload)}  ${v3Name}\n`,
    );

    const cpuDir = makeTempDir("alolite-cpuinfo-");
    const v3CpuInfo = join(cpuDir, "cpuinfo-v3");
    writeFileSync(
      v3CpuInfo,
      "processor\t: 0\nflags\t\t: fpu sse4_2 avx avx2 fma bmi1 bmi2 movbe f16c\n",
    );
    const v2CpuInfo = join(cpuDir, "cpuinfo-v2");
    writeFileSync(v2CpuInfo, "processor\t: 0\nflags\t\t: fpu sse4_2 popcnt cx16\n");

    const homeV3 = makeTempDir("alolite-home-v3-");
    const resV3 = runScript([], {
      HOME: homeV3,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
      ALOLITE_CPUINFO: v3CpuInfo,
    });
    expect(resV3.exitCode).toBe(0);
    expect(resV3.stdout.toString()).toContain(v3Name);
    expect(readFileSync(join(homeV3, ".local/bin/alolite-desktop"), "utf8")).toBe(v3Payload);

    const homeV2 = makeTempDir("alolite-home-v2-");
    const resV2 = runScript([], {
      HOME: homeV2,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
      ALOLITE_CPUINFO: v2CpuInfo,
    });
    expect(resV2.exitCode).toBe(0);
    expect(resV2.stdout.toString()).toContain(v2Name);
    expect(readFileSync(join(homeV2, ".local/bin/alolite-desktop"), "utf8")).toBe(v2Payload);

    const homeOverride = makeTempDir("alolite-home-override-");
    const resOverride = runScript([], {
      HOME: homeOverride,
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_BASE_URL: `file://${repoDir}`,
      ALOLITE_CPUINFO: v3CpuInfo,
      ALOLITE_CPU_PROFILE: "v2",
    });
    expect(resOverride.exitCode).toBe(0);
    expect(resOverride.stdout.toString()).toContain(v2Name);

    const resInvalid = runScript([], {
      ALOLITE_INSTALL_METHOD: "appimage",
      ALOLITE_CPU_PROFILE: "v99",
    });
    expect(resInvalid.exitCode).not.toBe(0);
    expect(resInvalid.stderr.toString()).toContain("ALOLITE_CPU_PROFILE");
  });
});
