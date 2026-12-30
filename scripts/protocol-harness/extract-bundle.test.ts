import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  extractFromBundleSource,
  normalizeDomainName,
  parseExtractCli,
  parseWasmExports,
  renderMarkdownReport,
  runExtract,
  scanIpcGlobals,
} from "./extract-bundle.ts";
import { parseHttpTableSource } from "./registry.ts";
import {
  assertAllowedDownloadUrl,
  extractVersionFromFilename,
  parseUnpackCli,
  prepareUnpackedApp,
  readAsarHeader,
  unpackAsar,
} from "./unpack.ts";

function buildSyntheticAsar(
  entries: Array<{ path: string; content: string; unpacked?: boolean }>,
  outPath: string,
): void {
  const tree: { files: Record<string, Record<string, unknown>> } = { files: {} };
  const payloads: Buffer[] = [];
  let offset = 0;

  for (const entry of entries) {
    const parts = entry.path.split("/");
    let cur: Record<string, unknown> = tree.files;
    for (let i = 0; i < parts.length - 1; i += 1) {
      const dirName = parts[i] ?? "";
      cur[dirName] ??= { files: {} };
      cur = (cur[dirName] as { files: Record<string, unknown> }).files;
    }
    const fileName = parts[parts.length - 1] ?? "";
    if (entry.unpacked) {
      cur[fileName] = { size: Buffer.byteLength(entry.content), unpacked: true };
      const unpackedDir = `${outPath}.unpacked`;
      mkdirSync(join(unpackedDir, ...parts.slice(0, -1)), { recursive: true });
      writeFileSync(join(unpackedDir, ...parts), entry.content, "utf8");
    } else {
      const buf = Buffer.from(entry.content, "utf8");
      cur[fileName] = { size: buf.length, offset: String(offset) };
      payloads.push(buf);
      offset += buf.length;
    }
  }

  const jsonBuf = Buffer.from(JSON.stringify(tree), "utf8");
  const alignedJsonLen = Math.ceil(jsonBuf.length / 4) * 4;
  const headerBuf = Buffer.alloc(16 + alignedJsonLen);
  headerBuf.writeUInt32LE(4, 0);
  headerBuf.writeUInt32LE(8 + alignedJsonLen, 4);
  headerBuf.writeUInt32LE(4 + alignedJsonLen, 8);
  headerBuf.writeUInt32LE(jsonBuf.length, 12);
  jsonBuf.copy(headerBuf, 16);

  writeFileSync(outPath, Buffer.concat([headerBuf, ...payloads]));
}

describe("protocol-harness unpack", () => {
  test("reads ASAR pickle header and unpacks nested + companion unpacked files", () => {
    const tmp = mkdtempSync(join(tmpdir(), "alolite-asar-test-"));
    try {
      const asarPath = join(tmp, "app.asar");
      buildSyntheticAsar(
        [
          { path: "package.json", content: '{"version":"26.11.12"}' },
          { path: "pc-dist/compact-app-pc.abc.js", content: "console.log('ok');" },
          { path: "native/helper.txt", content: "unpacked-payload", unpacked: true },
        ],
        asarPath,
      );

      const { dataOffset } = readAsarHeader(asarPath);
      expect(dataOffset).toBeGreaterThan(16);

      const outDir = join(tmp, "out");
      const count = unpackAsar(asarPath, outDir);
      expect(count).toBe(3);
      expect(readFileSync(join(outDir, "package.json"), "utf8")).toBe('{"version":"26.11.12"}');
      expect(readFileSync(join(outDir, "pc-dist/compact-app-pc.abc.js"), "utf8")).toBe(
        "console.log('ok');",
      );
      expect(readFileSync(join(outDir, "native/helper.txt"), "utf8")).toBe("unpacked-payload");

      const prepared = prepareUnpackedApp({ inputPath: outDir });
      expect(prepared.reusedExisting).toBe(true);
      expect(prepared.sourceKind).toBe("directory");
      expect(prepared.appDir).toBe(outDir);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });

  test("rejects ASAR entries containing path traversal segments", () => {
    const tmp = mkdtempSync(join(tmpdir(), "alolite-asar-bad-"));
    try {
      const asarPath = join(tmp, "bad.asar");
      const badTree = { files: { "../evil.js": { size: 1, offset: "0" } } };
      const jsonBuf = Buffer.from(JSON.stringify(badTree), "utf8");
      const aligned = Math.ceil(jsonBuf.length / 4) * 4;
      const hdr = Buffer.alloc(16 + aligned);
      hdr.writeUInt32LE(4, 0);
      hdr.writeUInt32LE(8 + aligned, 4);
      hdr.writeUInt32LE(4 + aligned, 8);
      hdr.writeUInt32LE(jsonBuf.length, 12);
      jsonBuf.copy(hdr, 16);
      writeFileSync(asarPath, Buffer.concat([hdr, Buffer.from("x")]));

      expect(() => unpackAsar(asarPath, join(tmp, "out"))).toThrow(/Unsafe ASAR/);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});

describe("protocol-harness extract-bundle", () => {
  const SYNTHETIC_BUNDLE = `
    const DOMAINS={ALIAS:"alias",CHAT:"chat",CHAT_E2EE:"chat_e2e",VOICE_CALL:"voice_call",GROUP_CLOUD:"group_cloud_message"};
    const WS={AUTHEN:1,PING:2,PUSH_MSG_1_1:501,PUSH_MSG_GROUP:521};
    const E2EE={MSG_11_PC_SF_ID:713,MSG_11_WEB_SF_ID:715};
    const CLOSE={NORMAL_CLOSURE:1e3,NOT_AUTHENTICATED:3e3};
    const SIG={SignalCommands:{INIT:{INIT_SESSION:543},MSG:{RECEIVE_ONEONE:551},ACK:{DELIVER_SEEN_ONEONE:553}}};
    const modules={
      "Vjnf":function(e,t,n){"use strict";n.d(t,"a",(function(){return a})),n.d(t,"b",(function(){return r}));const a=16301,r="/api/v1/emoji-status/friends"},
      "PLyl":function(e,t,n){"use strict";n.d(t,"a",function(){return A}),n.d(t,"c",function(){return d});const a=72,d="/api/banner/v1/info",A=16181},
      "Z1mH":function(e,t,n){"use strict";n.d(t,"A",(function(){return O}));const O={GetSetting:{CMD:13395,PATH:"/api/aifeatures/translate/v1/setting"}}},
      "bI/2":function(e,t,n){"use strict";n.d(t,"a",(function(){return p.A}));var p=n("Z1mH")},
      "675T":function(e,t,n){
      const r=i.a.ALIAS,l=i.a.CHAT;
      const s={12200:{domainType:r,commandId:12200,path:"/api/alias/list"},11151:{domainType:l,commandId:11151,path:"/api/message/sms"},11146:{domainType:l,commandId:11146,path:"/api/message/sharefile_full"}};
      const p=(e,t)=>{Object(A.a)(m,i.a.CHAT_E2EE,e,t)};
      p(16e3,"/api/e2ee/pc/message/sms");
      const $=(e,t)=>{Object(A.a)(Z,i.a.GROUP_CLOUD,e,t)};
      $(12507,"/api/cm/getold");
      const Q=(e,t)=>{Object(A.a)(q,Y.default.authDomain,e,t)};
      Q(11133,"/api/login/reqqr");
      var ve=n("Vjnf");const Ie=i.a.EMOJI_STATUS,be={[ve.a]:{domainType:Ie,commandId:ve.a,path:ve.b}};
      var Re=n("PLyl");const Oe={};((e,t)=>{Object(A.a)(Oe,i.a.BANNER,e,t)})(Re.a,Re.c);
      var Ce=n("bI/2");const Ne=i.b.getAIFeaturesDomain(),we={[Ce.a.GetSetting.CMD]:{domainType:Ne,commandId:Ce.a.GetSetting.CMD,path:Ce.a.GetSetting.PATH}};
    }};
    class Service{
      static sendText(e,t){
        let d={message:t,clientId:1};
        d.toid=e;
        return this._postSendMsg({path:"/api/message/sms"},"params="+encodeURIComponent(s.default.encodeAES(JSON.stringify(d))),{},11151,0);
      }
      static async getQRCode(e){
        let l={imei:e,qr_form:0};
        let{params:c,enk:d}=await this.encryptParam(l,"reqqr");
        return this.decryptResp(d,this._get("/api/login/reqqr",c,11133));
      }
      static listAlias(e){
        return this._get("/api/alias/list",Object(i.a)(Object(i.a)({},this._getCommonParamsObj()),{},{params:e,os:1}),12200);
      }
      static submitSurvey(){
        return this._post("/api/survey/iap/nps","params=x",null,1201);
      }
      static getKickoutInfo(e){
        return this._post("/api/session/kickout-info","token="+e,null,15300);
      }
      static migrateSS(e){
        const s={imei:e,source_domain:"a"};
        return this._post("/api/login/migrateSS",this._constructUrlParams(s),null,12602);
      }
      static sendFile(e,t,r){
        let o='{"toid":"'+e+'", "clientId":"'+r+'"}',c=11146;
        let u=new FormData;
        return u.append("fileContent",t),this._post("/api/message/sharefile_full?params="+encodeURIComponent(encodeAES(o))+"&type="+2,u,{},c);
      }
    }
    async function caller(){
      const res=await Service.listAlias("x");
      console.log(res?.data?.items,res.error_code);
      Service.sendText("1","hi").then((r)=>console.log(r.msgId,r.data.ts));
      const {data:{sessionId},error_code}=await Service.getKickoutInfo("tok");
      console.log(sessionId,error_code);
      Service.migrateSS("im").then(ok).then(({status})=>console.log(status));
    }
  `;

  test("extracts registry entries, helper domains, scientific IDs, params, response hints, and WS constants", () => {
    const rust = parseHttpTableSource(`
      CommandSpec::new(11151, ApiDomain::Chat, "/api/message/sms"),
      CommandSpec::new(12200, ApiDomain::Alias, "/api/alias/list"),
    `);
    const result = extractFromBundleSource(SYNTHETIC_BUNDLE, { rustRegistry: rust });

    expect(result.domains.VOICE_CALL).toBe("voice_call");
    expect(result.wsCommands).toEqual([
      { name: "AUTHEN", code: 1, group: "ws" },
      { name: "PING", code: 2, group: "ws" },
      { name: "PUSH_MSG_1_1", code: 501, group: "ws" },
      { name: "PUSH_MSG_GROUP", code: 521, group: "ws" },
      { name: "INIT_INIT_SESSION", code: 543, group: "signal" },
      { name: "MSG_RECEIVE_ONEONE", code: 551, group: "signal" },
      { name: "ACK_DELIVER_SEEN_ONEONE", code: 553, group: "signal" },
      { name: "MSG_11_PC_SF_ID", code: 713, group: "e2ee" },
      { name: "MSG_11_WEB_SF_ID", code: 715, group: "e2ee" },
      { name: "NORMAL_CLOSURE", code: 1000, group: "close" },
      { name: "NOT_AUTHENTICATED", code: 3000, group: "close" },
    ]);

    const byId = new Map(result.endpoints.map((e) => [e.cmdId, e]));
    expect(byId.get(16000)?.path).toBe("/api/e2ee/pc/message/sms");
    expect(byId.get(16000)?.domain).toBe("ChatE2ee");
    expect(byId.get(12507)?.domain).toBe("GroupCloud");
    expect(byId.get(11133)?.domain).toBe("Auth");
    expect(byId.get(11133)?.rustRegistered).toBe(false);
    expect(byId.get(16301)?.path).toBe("/api/v1/emoji-status/friends");
    expect(byId.get(16301)?.domain).toBe("EmojiStatus");
    expect(byId.get(16181)?.path).toBe("/api/banner/v1/info");
    expect(byId.get(16181)?.domain).toBe("Banner");
    expect(byId.get(13395)?.path).toBe("/api/aifeatures/translate/v1/setting");
    expect(byId.get(13395)?.domain).toBe("AiFeatures");

    const sms = byId.get(11151);
    expect(sms?.rustRegistered).toBe(true);
    expect(sms?.methods[0]?.httpMethod).toBe("POST");
    expect(sms?.methods[0]?.encryption).toBe("encodeAES");
    expect(sms?.methods[0]?.paramKeys).toEqual(["clientId", "message", "toid"]);
    expect(sms?.methods[0]?.responseHints).toEqual(["data.ts", "msgId"]);

    const qr = byId.get(11133);
    expect(qr?.methods[0]?.httpMethod).toBe("GET");
    expect(qr?.methods[0]?.encryption).toBe("encryptParam");
    expect(qr?.methods[0]?.paramKeys).toEqual(["imei", "qr_form"]);

    const alias = byId.get(12200);
    expect(alias?.methods[0]?.queryKeys).toEqual(["os"]);
    expect(alias?.methods[0]?.responseHints).toEqual(["data.items", "error_code"]);

    expect(byId.get(1201)?.path).toBe("/api/survey/iap/nps");
    expect(byId.get(1201)?.source).toBe("call-site");
    expect(byId.get(15300)?.path).toBe("/api/session/kickout-info");
    expect(byId.get(15300)?.source).toBe("call-site");
    expect(byId.get(15300)?.methods[0]?.paramKeys).toEqual(["token"]);
    expect(byId.get(15300)?.methods[0]?.responseHints).toEqual([
      "data",
      "data.sessionId",
      "error_code",
    ]);
    expect(byId.get(12602)?.methods[0]?.paramKeys).toEqual(["imei", "source_domain"]);
    expect(byId.get(12602)?.methods[0]?.responseHints).toEqual(["status"]);
    expect(byId.get(11146)?.methods[0]?.paramKeys).toEqual(["clientId", "fileContent", "toid"]);
    expect(byId.get(11146)?.methods[0]?.queryKeys).toEqual(["type"]);
  });

  test("runExtract diffs unpacked ASAR against http_table.rs and renders markdown", () => {
    const tmp = mkdtempSync(join(tmpdir(), "alolite-extract-run-"));
    try {
      const asarPath = join(tmp, "app.asar");
      const tablePath = join(tmp, "http_table.rs");
      buildSyntheticAsar(
        [
          { path: "package.json", content: '{"version":"26.11.12"}' },
          { path: "pc-dist/compact-app-pc.deadbeef.js", content: SYNTHETIC_BUNDLE },
          {
            path: "pc-dist/signal/MessageProtocol.proto",
            content:
              'syntax = "proto2";\npackage Demo;\nmessage SignalMessage {}\nenum Kind { A = 1; }\n',
          },
        ],
        asarPath,
      );
      writeFileSync(
        tablePath,
        [
          'CommandSpec::new(11151, ApiDomain::Chat, "/api/message/sms"),',
          'CommandSpec::new(19999, ApiDomain::Chat, "/api/legacy/only-rust"),',
        ].join("\n"),
        "utf8",
      );

      const report = runExtract({
        inputPath: asarPath,
        workDir: join(tmp, "work"),
        domain: "unregistered",
        keepUnpacked: false,
        includeResponseHints: true,
        registryPath: tablePath,
      });

      expect(report.appVersion).toBe("26.11.12");
      expect(report.registryDiff.matchedCount).toBe(1);
      expect(report.registryDiff.onlyInRust.map((x) => x.cmdId)).toEqual([19999]);
      expect(report.registryDiff.missingFromRust.map((x) => x.cmdId)).toEqual([
        1201, 11133, 11146, 12200, 12507, 12602, 13395, 15300, 16000, 16181, 16301,
      ]);
      expect(report.httpEndpoints.every((e) => !e.rustRegistered)).toBe(true);
      expect(report.protoFiles).toEqual([
        {
          file: "pc-dist/signal/MessageProtocol.proto",
          syntax: "proto2",
          packageName: "Demo",
          messageCount: 1,
          messages: ["SignalMessage"],
          enums: ["Kind"],
        },
      ]);

      const md = renderMarkdownReport(report);
      expect(md).toContain("# Static Protocol Extraction Report");
      expect(md).toContain("/api/login/reqqr");
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });

  test("normalizes domain names and parses CLI flags", () => {
    expect(normalizeDomainName("i.a.CHAT_E2EE_GROUP")).toBe("ChatE2eeGroup");
    expect(normalizeDomainName("Y.default.authDomain")).toBe("Auth");
    expect(normalizeDomainName("i.b.getZInstantMsgDomain()")).toBe("ZInstantMsg");

    const cli = parseExtractCli([
      "-i",
      "app.asar",
      "-o",
      "out.md",
      "--format",
      "markdown",
      "--domain",
      "group-call",
      "--keep-unpacked",
      "--no-response-hints",
      "--summary",
    ]);
    expect(cli.input).toBe("app.asar");
    expect(cli.out).toBe("out.md");
    expect(cli.format).toBe("markdown");
    expect(cli.domain).toBe("group-call");
    expect(cli.keepUnpacked).toBe(true);
    expect(cli.includeResponseHints).toBe(false);
    expect(cli.summary).toBe(true);
  });

  test("parses WebAssembly binary export section (func and memory exports)", () => {
    const enc = new TextEncoder();
    const encodeExport = (name: string, kind: number, index: number): number[] => {
      const nb = [...enc.encode(name)];
      return [nb.length, ...nb, kind, index];
    };
    const secBody = [2, ...encodeExport("memory", 2, 0), ...encodeExport("zprotoTestFn", 0, 3)];
    const wasm = new Uint8Array([
      0x00,
      0x61,
      0x73,
      0x6d,
      0x01,
      0x00,
      0x00,
      0x00,
      0x07,
      secBody.length,
      ...secBody,
    ]);

    expect(parseWasmExports(wasm)).toEqual([
      { name: "zprotoTestFn", kind: "func", index: 3 },
      { name: "memory", kind: "memory", index: 0 },
    ]);
    expect(() => parseWasmExports(new Uint8Array([1, 2, 3, 4]))).toThrow(/Invalid WebAssembly/);
  });

  test("extracts TS numeric enum registry modules and preserves colliding cmdIds", () => {
    const enumBundle = `
      "1LoH":function(e,t,n){
        const i={};
        let o=function(e){
          return e[e.verify=12740]="verify",e[e.download_url=12743]="download_url",e[e.family_profile=12757]="family_profile",e
        }({});
        const l=(e,t)=>{Object(a.a)(i,r.a.CLOUD_API,e,t)};
        var c,d;
        l(o.verify,"/cloudmedia/queue/pc/verify"),
        l(o.download_url,"/cloudmedia/downloadurls/pc/v1"),
        c=o.family_profile,d="/zfamily/pc/family-profile/v1/family",Object(a.a)(i,r.a.CLOUD_FAMILY_API,c,d)
      },
      "authMod":function(e,t,n){
        class AuthSvc {
          static logOutV2(e){
            const url=Y.default.authDomain+"/api/v2/login/logOut?"+this._getCommonParams();
            return this._post(url,"params=x",null,12743);
          }
        }
      }
    `;
    const rust = parseHttpTableSource(`
      CommandSpec::new(12740, ApiDomain::CloudApi, "/cloudmedia/queue/pc/verify"),
      CommandSpec::new(12743, ApiDomain::Auth, "/api/v2/login/logOut"),
      CommandSpec::new(12757, ApiDomain::CloudFamilyApi, "/zfamily/pc/family-profile/v1/family"),
      pub const COMMAND_COLLISIONS: &[CommandSpec] = &[CommandSpec::new(
        12743,
        ApiDomain::CloudApi,
        "/cloudmedia/downloadurls/pc/v1",
      )];
    `);

    const extracted = extractFromBundleSource(enumBundle, { rustRegistry: rust });
    const verify = extracted.endpoints.find((e) => e.cmdId === 12740);
    const dl = extracted.endpoints.find(
      (e) => e.cmdId === 12743 && e.path === "/cloudmedia/downloadurls/pc/v1",
    );
    const logout = extracted.endpoints.find(
      (e) => e.cmdId === 12743 && e.path === "/api/v2/login/logOut",
    );
    const family = extracted.endpoints.find((e) => e.cmdId === 12757);

    expect(verify?.domain).toBe("CloudApi");
    expect(verify?.rustRegistered).toBe(true);
    expect(dl?.domain).toBe("CloudApi");
    expect(dl?.source).toBe("registry-enum");
    expect(dl?.rustRegistered).toBe(true);
    expect(dl?.methods).toEqual([]);
    expect(logout?.domain).toBe("Auth");
    expect(logout?.methods.map((m) => m.name)).toEqual(["logOutV2"]);
    expect(family?.domain).toBe("CloudFamilyApi");
    expect(family?.rustRegistered).toBe(true);
  });

  test("parses unpack CLI flags, latest alias, versions, and download host allowlist", () => {
    const cliLatest = parseUnpackCli(["latest", "--check", "--platform", "mac-arm64"]);
    expect(cliLatest.latest).toBe(true);
    expect(cliLatest.check).toBe(true);
    expect(cliLatest.platform).toBe("mac-arm64");

    const cliFlag = parseUnpackCli(["--latest", "--force", "--out", "temp/custom", "--js-only"]);
    expect(cliFlag.latest).toBe(true);
    expect(cliFlag.force).toBe(true);
    expect(cliFlag.workDir).toBe("temp/custom");
    expect(cliFlag.jsOnly).toBe(true);

    expect(parseUnpackCli(["-i", "app.asar"]).input).toBe("app.asar");
    expect(() => parseUnpackCli(["--platform", "linux"])).toThrow(/Unknown platform/);

    expect(extractVersionFromFilename("ZaloSetup-x64-26.12.20.exe")).toBe("26.12.20");
    expect(extractVersionFromFilename("ZaloSetup-universal-26.12.20.dmg")).toBe("26.12.20");

    expect(
      assertAllowedDownloadUrl("https://res-download-pc-te-vnso-tt-59.zadn.vn/win/app.exe")
        .hostname,
    ).toBe("res-download-pc-te-vnso-tt-59.zadn.vn");
    expect(() => assertAllowedDownloadUrl("http://zalo.me/file.exe")).toThrow(/non-HTTPS/);
    expect(() => assertAllowedDownloadUrl("https://evil.example/file.exe")).toThrow(/untrusted/);
  });

  test("attaches enum wrapper methods, local label constants, and scans preload IPC globals", () => {
    const bundle = `
      "1LoH":function(e,t,n){
        const i={};
        let o=function(e){
          return e[e.verify=12740]="verify",e[e.download_url=12743]="download_url",e[e.submit_media_ext_info=12745]="submit_media_ext_info",e
        }({});
        const l=(e,t)=>{Object(a.a)(i,r.a.CLOUD_API,e,t)};
        l(o.verify,"/cloudmedia/queue/pc/verify"),
        l(o.download_url,"/cloudmedia/downloadurls/pc/v1"),
        l(o.submit_media_ext_info,"/cloudmedia/queue/pc/submitMediaExtInfo")
      },
      "lblMod":function(e,t,n){
        const r=2,a=12163,i=12164,l="/api/convlabel/manage/add",c="/api/convlabel/manage/update";
      },
      "cloudSvc":function(e,t,n){
        var c=n("1LoH");
        class L{
          static async verifyCloudMedia(t){
            const s=c.a.verify,d={lastNoiseId:t},u=s+"?params="+L.encodeParams(d);
            return (new N).run(u,null,s);
          }
          static async submitMediaExtInfo(t){
            const n=c.a.submit_media_ext_info;
            return new N(O.post).run(n,"params="+L.encodeParams({ext:t}),n);
          }
        }
      }
    `;
    const rust = parseHttpTableSource(`
      CommandSpec::new(12163, ApiDomain::Label, "/api/convlabel/manage/add"),
      CommandSpec::new(12164, ApiDomain::Label, "/api/convlabel/manage/update"),
      CommandSpec::new(12740, ApiDomain::CloudApi, "/cloudmedia/queue/pc/verify"),
      CommandSpec::new(12743, ApiDomain::Auth, "/api/v2/login/logOut"),
      CommandSpec::new(12745, ApiDomain::CloudApi, "/cloudmedia/queue/pc/submitMediaExtInfo"),
      pub const COMMAND_COLLISIONS: &[CommandSpec] = &[CommandSpec::new(
        12743,
        ApiDomain::CloudApi,
        "/cloudmedia/downloadurls/pc/v1",
      )];
    `);

    const extracted = extractFromBundleSource(bundle, { rustRegistry: rust });
    const verify = extracted.endpoints.find((e) => e.cmdId === 12740);
    const submit = extracted.endpoints.find((e) => e.cmdId === 12745);
    const labelAdd = extracted.endpoints.find((e) => e.cmdId === 12163);

    expect(verify?.methods.map((m) => [m.name, m.httpMethod, m.paramKeys])).toEqual([
      ["verifyCloudMedia", "GET", ["lastNoiseId"]],
    ]);
    expect(submit?.methods.map((m) => [m.name, m.httpMethod, m.paramKeys])).toEqual([
      ["submitMediaExtInfo", "POST", ["ext"]],
    ]);
    expect(labelAdd?.domain).toBe("Label");
    expect(labelAdd?.rustRegistered).toBe(true);

    const tmp = mkdtempSync(join(tmpdir(), "alolite-ipc-test-"));
    try {
      mkdirSync(join(tmp, "main-dist"), { recursive: true });
      writeFileSync(
        join(tmp, "main-dist", "preload-render.js"),
        'contextBridge.exposeInMainWorld("$zcall",{});contextBridge.exposeInMainWorld("$zapp",{});',
        "utf8",
      );
      expect(scanIpcGlobals(tmp)).toEqual(["$zapp", "$zcall"]);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});
