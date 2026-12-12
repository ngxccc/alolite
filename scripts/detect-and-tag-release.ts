#!/usr/bin/env bun

import { spawnSync } from "node:child_process";
import { appendFileSync } from "node:fs";

const SEMVER_TAG_RE = /^v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$/;

export function isValidReleaseTag(tag: string): boolean {
  return SEMVER_TAG_RE.test(tag);
}

export function parseReleaseTag(subject: string): string | null {
  const match = subject
    .trim()
    .match(/^chore\(release\):\s*v?([0-9]+\.[0-9]+\.[0-9]+)(?:\s+\(#\d+\))?$/);
  return match ? `v${match[1]}` : null;
}

if (import.meta.main) {
  const refType = process.argv[2] ?? process.env["GITHUB_REF_TYPE"] ?? "";
  const refName = process.argv[3] ?? process.env["GITHUB_REF_NAME"] ?? "";
  const eventName = process.argv[4] ?? process.env["GITHUB_EVENT_NAME"] ?? "";
  const manualTag = process.argv[5] ?? "";
  const outputFile = process.env["GITHUB_OUTPUT"] ?? "/dev/null";

  const setOutput = (shouldRelease: boolean, tagName = "") => {
    if (shouldRelease && !isValidReleaseTag(tagName)) {
      console.error(
        `Refusing to write invalid tag_name to GITHUB_OUTPUT: ${JSON.stringify(tagName)}`,
      );
      process.exit(1);
    }
    appendFileSync(outputFile, `should_release=${shouldRelease}\ntag_name=${tagName}\n`, "utf8");
  };

  if (refType === "tag") {
    if (!isValidReleaseTag(refName)) {
      console.error(`Invalid release tag refName: ${JSON.stringify(refName)}`);
      setOutput(false);
      process.exit(1);
    }
    console.log(`Direct tag push detected: ${refName}`);
    setOutput(true, refName);
    process.exit(0);
  }

  if (eventName === "workflow_dispatch" && manualTag) {
    if (!isValidReleaseTag(manualTag)) {
      console.error(`Invalid manual release tag: ${JSON.stringify(manualTag)}`);
      setOutput(false);
      process.exit(1);
    }
    console.log(`Manual workflow dispatch release: ${manualTag}`);
    setOutput(true, manualTag);
    process.exit(0);
  }

  const logRes = spawnSync("git", ["log", "-1", "--pretty=%B"], {
    encoding: "utf-8",
  });
  const commitMsg = logRes.stdout.trim();
  const subject = commitMsg.split("\n")[0]?.trim() ?? "";
  console.log(`Evaluating recent commit: ${subject}`);

  const tag = parseReleaseTag(subject);
  if (tag) {
    console.log(`Matched release commit for tag: ${tag}`);
    spawnSync("git", ["fetch", "--tags", "origin"]);

    const tagCheck = spawnSync("git", ["rev-parse", tag]);
    if (tagCheck.status === 0) {
      console.log(`Tag ${tag} already exists, skipping release.`);
      setOutput(false);
    } else {
      spawnSync("git", ["config", "user.name", "github-actions[bot]"]);
      spawnSync("git", ["config", "user.email", "github-actions[bot]@users.noreply.github.com"]);
      const create = spawnSync("git", ["tag", "-a", tag, "-m", tag]);
      if (create.status !== 0) {
        console.error(`Failed to create tag ${tag}`);
        setOutput(false);
        process.exit(1);
      }
      const push = spawnSync("git", ["push", "origin", tag]);
      if (push.status !== 0) {
        console.error(`Failed to push tag ${tag}`);
        setOutput(false);
        process.exit(1);
      }
      console.log(`Created and pushed tag ${tag}`);
      setOutput(true, tag);
    }
  } else {
    console.log("Not a release commit, skipping release workflow.");
    setOutput(false);
  }
}
