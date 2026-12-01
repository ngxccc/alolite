# Legal notice and compliance policy for AloLite

## 1. Trademark notice and nominative fair use

- "Zalo" is a registered trademark of VNG Corporation in the Socialist Republic of Vietnam and internationally.
- AloLite is an independent, third-party open-source project. It is not affiliated with, endorsed by, sponsored by, or associated with VNG Corporation or its subsidiaries.
- References to "Zalo" in this repository, source code identifiers, commit history, and technical documentation are made for nominative fair use to identify the network protocol and compatibility target. The project name, public releases, and logos do not use VNG Corporation's trademarks as brand identifiers.

---

## 2. Copyright and clean-room interoperability

AloLite is an independent, clean-room software client built for technical research and platform interoperability on Linux.

### 2.1 Statutory basis for interoperability

1. **Socialist Republic of Vietnam, Law on Intellectual Property (Articles 20 and 50a).**
   Permits decompilation, reverse engineering, and technical analysis of computer programs to achieve interoperability between independently created software programs, provided it does not prejudice the normal exploitation of the work.
2. **United States, 17 U.S.C. § 1201(f) (Reverse Engineering Exemption).**
   Permits reverse engineering of technological protection measures to enable interoperability of an independently created computer program with other programs.
3. **European Union, Directive 2009/24/EC (Article 6, Decompilation).**
   Authorizes decompilation without the owner's authorization where reproduction of the code and translation of its form are indispensable to obtain the information necessary to achieve interoperability of an independently created computer program with other programs.

### 2.2 Clean-room engineering invariants

- **Zero source code infringement.** No decompiled C/C++ source code, disassembly dumps, proprietary headers, or extracted JavaScript bundles from official packages are committed to this repository.
- **Independent Rust implementation.** All cryptographic routines (`ParamCipher v2`, `AES-CBC`, `AES-GCM`, `signkey`), frame codecs, data models, and network state machines are authored in pure Rust.
- **Zero bundled copyrighted media.** No proprietary artwork, official application icons, copyrighted sticker sets, audio notification files, or font binaries belonging to VNG Corporation or third parties may be distributed in this Git repository. All media loads dynamically at runtime under the user's authenticated session.

---

## 3. Naming and branding policy

To prevent consumer confusion and comply with trademark law:

1. **Product name.** The application is branded as AloLite. Binary packages, desktop entries, and public distribution metadata must use `alolite` or `alolite-desktop`.
2. **Internal module structure.** Protocol implementation layers use neutral technical names (`src/protocol/`) rather than trademarked commercial brands.
3. **Application artwork.** All icons, branding assets, and UI elements must be original works authored for AloLite or sourced under permissive open-source licenses (such as Lucide icons and SIL OFL fonts). Official brand logos, including the Zalo rounded square "Z" logo, are prohibited.

---

## 4. Acceptable use policy

Users and contributors of AloLite agree to these terms:

1. **Personal and legitimate use.** AloLite is intended for individual users accessing their own lawful personal accounts on unsupported platforms such as Linux desktops.
   - **No automated spamming or harassment.** Automated unsolicited bulk messaging, automated calling, and harassment are prohibited.
   - **No data scraping.** Harvesting, scraping, or extracting personal information from other users without consent is prohibited.
   - **No denial of service.** Circumventing rate limits, exploiting vulnerabilities, or overloading service infrastructure is prohibited.
2. **Non-commercial distribution.** AloLite is distributed free of charge under the Alolite Source-Available and Non-Commercial License (see `LICENSE`). It contains no advertisements, telemetry tracking, premium tiers, or commercial monetization.

---

## 5. Disclaimer of warranties and limitation of liability

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
