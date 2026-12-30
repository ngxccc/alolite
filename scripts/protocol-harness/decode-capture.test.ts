import { describe, expect, test } from "bun:test";
import { gzipSync } from "node:zlib";
import {
  decodeAes,
  decodeHar,
  decodeJsonl,
  encodeAes,
  parseCli,
  parseSecretKey,
  redactValue,
  summarizeSchemas,
} from "./decode-capture.ts";
import { loadHttpRegistry, lookupCommand, parseHttpTableSource } from "./registry.ts";

describe("protocol-harness crypto", () => {
  test("parses 16-byte and 32-byte keys (raw and base64) and round-trips AES-CBC", () => {
    const key16 = parseSecretKey("0123456789abcdef");
    expect(key16.length).toBe(16);
    const enc16 = encodeAes(key16, JSON.stringify({ callId: 99, active: true }));
    expect(JSON.parse(decodeAes(key16, enc16))).toEqual({ callId: 99, active: true });

    const b64Key32 = Buffer.from("0123456789abcdef0123456789abcdef", "utf8").toString("base64");
    const key32 = parseSecretKey(b64Key32);
    expect(key32.length).toBe(32);
    const enc32 = encodeAes(key32, JSON.stringify({ groupId: "g1" }));
    expect(JSON.parse(decodeAes(key32, enc32))).toEqual({ groupId: "g1" });

    expect(() => parseSecretKey("short")).toThrow(/Invalid zpw_enk/);
  });

  test("redacts sensitive credentials, tokens, media keys, and PII recursively", () => {
    const redacted = redactValue({
      callId: 42,
      zpw_sek: "secret-cookie",
      nested: {
        srtpKey: "raw-srtp",
        icePwd: "secret-ice",
        phone: "0900000000",
        safeField: "ok",
      },
      items: [{ access_key: "abc", state: 1 }],
    });
    expect(redacted).toEqual({
      callId: 42,
      zpw_sek: "<REDACTED>",
      nested: {
        srtpKey: "<REDACTED>",
        icePwd: "<REDACTED>",
        phone: "<REDACTED>",
        safeField: "ok",
      },
      items: [{ access_key: "<REDACTED>", state: 1 }],
    });
  });
});

describe("protocol-harness registry", () => {
  test("loads real crates/alolite-protocol/src/registry/http_table.rs", () => {
    const registry = loadHttpRegistry();
    expect(registry.all.length).toBeGreaterThan(100);

    const sms = lookupCommand(registry, "/api/message/sms");
    expect(sms).toEqual({ id: 11151, domain: "Chat", path: "/api/message/sms" });

    const groupMsg = lookupCommand(registry, "/api/group/sendmsg/");
    expect(groupMsg).toEqual({ id: 11163, domain: "Group", path: "/api/group/sendmsg" });

    expect(lookupCommand(registry, "/api/unknown/new_endpoint")).toBeUndefined();
  });

  test("parses multi-line CommandSpec entries", () => {
    const sample = `
      CommandSpec::new(12043, ApiDomain::VoiceCall, "/api/voicecall/group/sharescreen"),
      CommandSpec::new(
        12044,
        ApiDomain::VoiceCall,
        "/api/voicecall/group/stopsharescreen",
      ),
    `;
    const index = parseHttpTableSource(sample);
    expect(index.all.length).toBe(2);
    expect(lookupCommand(index, "/api/voicecall/group/sharescreen")?.id).toBe(12043);
    expect(lookupCommand(index, "/api/voicecall/group/stopsharescreen")?.id).toBe(12044);
  });
});

describe("protocol-harness decoders", () => {
  const key = parseSecretKey("0123456789abcdef");
  const registry = parseHttpTableSource(`
    CommandSpec::new(11151, ApiDomain::Chat, "/api/message/sms"),
    CommandSpec::new(12043, ApiDomain::VoiceCall, "/api/voicecall/group/sharescreen"),
  `);

  test("decodes HAR HTTP + gzip binary WS frames, annotates registry, and filters by domain", () => {
    const reqEnc = encodeAes(key, JSON.stringify({ groupId: "g-77", uid: "u-1", token: "secret" }));
    const respEnc = encodeAes(
      key,
      JSON.stringify({ shareId: 10, srtpKey: "top-secret", uid: "u-1" }),
    );
    const chatReqEnc = encodeAes(key, JSON.stringify({ message: "hello", toUid: "u-2" }));

    const wsInner = encodeAes(key, JSON.stringify({ shareState: 1, uid: "u-1" }));
    const wsJson = JSON.stringify({ data: wsInner });
    const gz = gzipSync(Buffer.from(wsJson, "utf8"));
    const header = Buffer.alloc(4);
    header[0] = 1;
    header.writeUInt16LE(601, 1);
    header[3] = 2;
    const wsB64 = Buffer.concat([header, gz]).toString("base64");

    const har = {
      log: {
        entries: [
          {
            startedDateTime: "2026-04-18T10:00:00Z",
            request: {
              method: "POST",
              url: "https://chat.zalo.me/api/message/sms?zpw_ver=667",
              postData: { text: `params=${encodeURIComponent(chatReqEnc)}` },
            },
            response: {
              status: 200,
              content: { text: JSON.stringify({ error_code: 0, data: "" }) },
            },
          },
          {
            startedDateTime: "2026-04-18T10:00:01Z",
            request: {
              method: "POST",
              url: "https://voicecall.zalo.me/api/voicecall/group/sharescreen?zpw_ver=667",
              postData: { text: `params=${encodeURIComponent(reqEnc)}` },
            },
            response: {
              status: 200,
              content: { text: JSON.stringify({ error_code: 0, data: respEnc }) },
            },
          },
          {
            startedDateTime: "2026-04-18T10:00:02Z",
            request: {
              method: "GET",
              url: "https://voicecall.zalo.me/api/experimental/new_rpc",
            },
            response: {
              status: 200,
              content: { text: JSON.stringify({ error_code: 0, data: { ok: true } }) },
            },
          },
          {
            startedDateTime: "2026-04-18T10:00:03Z",
            request: { method: "GET", url: "wss://ws.zalo.me/ws" },
            _webSocketMessages: [{ type: "receive", opcode: 2, data: wsB64 }],
          },
        ],
      },
    };

    // Full-app capture (domain = all)
    const all = decodeHar(har, { key, domain: "all", registry, anonymizeIds: true });
    expect(all.length).toBe(4);
    expect(all[0]?.cmdId).toBe(11151);
    expect(all[0]?.domain).toBe("Chat");
    expect(all[0]?.registered).toBe(true);

    expect(all[1]?.cmdId).toBe(12043);
    expect(all[1]?.domain).toBe("VoiceCall");
    expect(all[1]?.requestParams).toEqual({
      groupId: "id_2",
      uid: "id_3",
      token: "<REDACTED>",
    });
    expect(all[1]?.responseEnvelope?.data).toEqual({
      shareId: 10,
      srtpKey: "<REDACTED>",
      uid: "id_3",
    });

    // Unregistered endpoint discovery
    const unreg = decodeHar(har, { key, domain: "unregistered", registry });
    const httpUnreg = unreg.filter((e) => e.kind === "http");
    expect(httpUnreg.length).toBe(1);
    expect(httpUnreg[0]?.path).toBe("/api/experimental/new_rpc");
    expect(httpUnreg[0]?.registered).toBe(false);

    // Group-call preset
    const groupCall = decodeHar(har, { key, domain: "group-call", registry });
    expect(groupCall.length).toBe(1);
    expect(groupCall[0]?.cmdId).toBe(12043);

    // Schema extraction
    const schemas = summarizeSchemas(all);
    const shareSchema = schemas.find((s) => s.path === "/api/voicecall/group/sharescreen");
    expect(shareSchema).toEqual({
      key: "POST /api/voicecall/group/sharescreen",
      kind: "http",
      method: "POST",
      path: "/api/voicecall/group/sharescreen",
      cmdId: 12043,
      domain: "VoiceCall",
      registered: true,
      count: 1,
      requestSchema: { groupId: "string", uid: "string", token: "string" },
      responseSchema: { shareId: "number", srtpKey: "string", uid: "string" },
    });

    const wsSchema = schemas.find((s) => s.kind === "ws");
    expect(wsSchema?.wsCmd).toBe(601);
    expect(wsSchema?.wsSubCmd).toBe(2);
  });

  test("decodes JSONL captures from mitm_capture.py", () => {
    const reqEnc = encodeAes(key, JSON.stringify({ callId: 55, cookie: "bad" }));
    const respEnc = encodeAes(key, JSON.stringify({ ok: 1 }));
    const jsonl = JSON.stringify({
      ts: "2026-04-18T10:01:00Z",
      kind: "http",
      method: "POST",
      url: "https://voicecall.zalo.me/api/voicecall/group/sharescreen",
      query: `params=${encodeURIComponent(reqEnc)}`,
      body: "",
      status: 200,
      response_body: JSON.stringify({ error_code: 0, data: respEnc }),
    });

    const decoded = decodeJsonl(jsonl, { key, domain: "call", registry });
    expect(decoded.length).toBe(1);
    expect(decoded[0]?.cmdId).toBe(12043);
    expect(decoded[0]?.requestParams).toEqual({ callId: 55, cookie: "<REDACTED>" });
    expect(decoded[0]?.responseEnvelope?.data).toEqual({ ok: 1 });
  });

  test("parses CLI flags cleanly", () => {
    const opts = parseCli([
      "--input",
      "temp/session.har",
      "--domain",
      "group-call",
      "--anonymize-ids",
      "--schema",
      "--out",
      "temp/out.json",
    ]);
    expect(opts).toEqual({
      input: "temp/session.har",
      out: "temp/out.json",
      domain: "group-call",
      anonymizeIds: true,
      schema: true,
      listDomains: false,
      help: false,
    });
  });
});
