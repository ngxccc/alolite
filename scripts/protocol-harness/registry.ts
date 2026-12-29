/**
 * Dynamic parser for `crates/alolite-protocol/src/registry/http_table.rs`.
 *
 * Keeps the protocol capture harness aligned with the Rust HTTP command
 * registry so captured requests are automatically annotated with their
 * command ID and ApiDomain, while flagging unregistered endpoints.
 */
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

export interface RegisteredCommand {
  id: number;
  domain: string;
  path: string;
}

export interface RegistryIndex {
  byPath: Map<string, RegisteredCommand[]>;
  byId: Map<number, RegisteredCommand[]>;
  all: RegisteredCommand[];
}

export const DOMAIN_PRESETS: Record<string, readonly string[]> = {
  all: [],
  auth: ["Auth", "AExtra", "QrCode", "Zwid", "Maintenance"],
  chat: [
    "Chat",
    "ChatE2ee",
    "ChatE2eeGroup",
    "Conversation",
    "PushAction",
    "Reaction",
    "QuickMessage",
    "ZInstantMsg",
    "AutoReply",
  ],
  group: ["Group", "GroupBoard", "GroupCloud", "GroupPoll", "Board"],
  call: ["VoiceCall"],
  "group-call": ["VoiceCall"],
  media: [
    "File",
    "Photo",
    "PhotoOriginal",
    "MediaStore",
    "MediaStoreSend2Me",
    "Sticker",
    "CloudApi",
    "CloudFamilyApi",
  ],
  social: [
    "Friend",
    "FriendBoard",
    "FriendLan",
    "Profile",
    "Alias",
    "EmojiStatus",
    "RecentSearch",
    "Banner",
  ],
  sync: ["SyncAction", "BackupPcMobile", "FallbackLp"],
  business: ["Catalog", "Label", "AiFeatures"],
  consent: ["Consent"],
};

const DEFAULT_TABLE_REL = "crates/alolite-protocol/src/registry/http_table.rs";
const COMMAND_SPEC_RE =
  /CommandSpec::new\(\s*(\d+),\s*ApiDomain::([A-Za-z0-9_]+),\s*"([^"]+)"\s*,?\s*\)/g;

export function normalizeApiPath(rawPath: string): string {
  const trimmed = rawPath.trim();
  if (trimmed.length > 1 && trimmed.endsWith("/")) {
    return trimmed.slice(0, -1);
  }
  return trimmed;
}

export function parseHttpTableSource(source: string): RegistryIndex {
  const byPath = new Map<string, RegisteredCommand[]>();
  const byId = new Map<number, RegisteredCommand[]>();
  const all: RegisteredCommand[] = [];

  for (const match of source.matchAll(COMMAND_SPEC_RE)) {
    const id = Number.parseInt(match[1] ?? "", 10);
    const domain = match[2] ?? "";
    const path = normalizeApiPath(match[3] ?? "");
    if (!Number.isFinite(id) || !domain || !path) continue;

    const spec: RegisteredCommand = { id, domain, path };
    all.push(spec);

    const existing = byPath.get(path);
    if (existing) {
      existing.push(spec);
    } else {
      byPath.set(path, [spec]);
    }

    const existingById = byId.get(id);
    if (existingById) {
      existingById.push(spec);
    } else {
      byId.set(id, [spec]);
    }
  }

  return { byPath, byId, all };
}

export function loadHttpRegistry(tablePath?: string): RegistryIndex {
  const resolved = tablePath ?? resolve(process.cwd(), DEFAULT_TABLE_REL);
  if (!existsSync(resolved)) {
    return { byPath: new Map(), byId: new Map(), all: [] };
  }
  return parseHttpTableSource(readFileSync(resolved, "utf8"));
}

export function lookupCommand(
  registry: RegistryIndex,
  rawPath: string,
): RegisteredCommand | undefined {
  const normalized = normalizeApiPath(rawPath);
  const exact = registry.byPath.get(normalized);
  if (exact && exact.length > 0) {
    return exact[0];
  }
  return undefined;
}

export function matchesDomainSelection(
  selection: string,
  command: RegisteredCommand | undefined,
  path: string,
  serializedPayload = "",
): boolean {
  const norm = selection.trim().toLowerCase();
  if (!norm || norm === "all") {
    return true;
  }
  if (norm === "unregistered") {
    return !command;
  }
  if (norm === "group-call") {
    const pathLower = path.toLowerCase();
    const payloadLower = serializedPayload.toLowerCase();
    return (
      pathLower.includes("/api/voicecall/group/") ||
      pathLower.includes("sharescreen") ||
      payloadLower.includes("sharescreen")
    );
  }

  const presetDomains = DOMAIN_PRESETS[norm];
  if (presetDomains) {
    if (command && presetDomains.includes(command.domain)) {
      return true;
    }
    if (norm === "call") {
      return path.toLowerCase().includes("/api/voicecall/");
    }
    return false;
  }

  // Exact ApiDomain name match (case-insensitive, e.g., "VoiceCall" or "GroupPoll").
  if (command && command.domain.toLowerCase() === norm) {
    return true;
  }
  return false;
}
