import { describe, expect, it } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import ts from "typescript";

const DESKTOP_ROOT = path.resolve(import.meta.dir, "..");
const SRC_ROOT = "src";
const SHARED_UI_PREFIX = "src/shared/ui/";
const FEATURES_PREFIX = "src/features/";

const FORBIDDEN_RAW_ELEMENTS = new Set([
  "table",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "th",
  "td",
  "caption",
  "textarea",
  "button",
  "input",
  "select",
]);

const FORBIDDEN_NESTED_IN_LABEL = new Set([
  "input",
  "Input",
  "button",
  "Button",
  "select",
  "Select",
  "SelectTrigger",
  "textarea",
  "Textarea",
  "a",
  "Link",
]);

const FORBIDDEN_CLICKABLE_NON_INTERACTIVE = new Set(["div", "img", "span"]);

const FORBIDDEN_TOKEN_BYPASSES: readonly { pattern: RegExp; label: string }[] = [
  {
    pattern:
      /\b(?:bg|text|border|ring|fill|stroke|from|to|via)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}\b/,
    label: "raw Tailwind palette color (use semantic tokens from globals.css)",
  },
  {
    pattern: /\b(?:bg|text|border|ring|fill|stroke)-\[#[0-9a-fA-F]{3,8}\b/,
    label: "arbitrary hex color utility (use semantic tokens from globals.css)",
  },
  { pattern: /\bfont-mono\b/, label: "font-mono (use default UI sans font with tabular-nums)" },
  { pattern: /\bbg-red-600\b/, label: "raw bg-red-600 (use bg-destructive)" },
  { pattern: /\bhover:bg-white\//, label: "raw hover:bg-white/* (use hover:bg-accent)" },
  { pattern: /text-\[hsl\(var\(/, label: "invalid hsl(var(...)) hex wrapper" },
  { pattern: /dark:border-\[rgba\(/, label: "raw dark:border-[rgba(...)] (use border-border)" },
];

function collectSourceFiles(rootDir: string): string[] {
  const results: string[] = [];
  if (!fs.existsSync(rootDir)) return results;

  for (const entry of fs.readdirSync(rootDir, { withFileTypes: true })) {
    const fullPath = path.join(rootDir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectSourceFiles(fullPath));
    } else if (entry.isFile() && /\.(?:ts|tsx)$/.test(entry.name)) {
      results.push(fullPath);
    }
  }

  return results.sort();
}

function parseSourceFile(filePath: string, sourceText: string): ts.SourceFile {
  const scriptKind = filePath.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  return ts.createSourceFile(filePath, sourceText, ts.ScriptTarget.Latest, true, scriptKind);
}

function hasJsxAttribute(attributes: ts.JsxAttributes, name: string): boolean {
  return attributes.properties.some(
    (attr) => ts.isJsxAttribute(attr) && ts.isIdentifier(attr.name) && attr.name.text === name,
  );
}

function getJsxStringAttribute(attributes: ts.JsxAttributes, name: string): string | null {
  for (const attr of attributes.properties) {
    if (ts.isJsxAttribute(attr) && ts.isIdentifier(attr.name) && attr.name.text === name) {
      if (attr.initializer && ts.isStringLiteral(attr.initializer)) {
        return attr.initializer.text;
      }
    }
  }
  return null;
}

function hasPrecedingAllowance(sourceText: string, lineNumber: number, marker: string): boolean {
  const lines = sourceText.split(/\r?\n/);
  const start = Math.max(0, lineNumber - 3);
  for (let i = start; i < lineNumber; i++) {
    if (lines[i]?.includes(marker)) {
      return true;
    }
  }
  return false;
}

function containsNestedDisallowedTag(
  root: ts.Node,
  labelLine: number,
  sourceFile: ts.SourceFile,
): string | null {
  let nestedTag: string | null = null;

  function visit(node: ts.Node): void {
    if (nestedTag) return;
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tagName = node.tagName.getText(sourceFile);
      if (FORBIDDEN_NESTED_IN_LABEL.has(tagName)) {
        nestedTag = `${tagName} at line ${labelLine}`;
        return;
      }
    }
    ts.forEachChild(node, visit);
  }

  ts.forEachChild(root, visit);
  return nestedTag;
}

/**
 * Inspects a TypeScript or TSX source string for raw `<label>` JSX elements, missing
 * `htmlFor` attributes on shared `<Label>` usages, and interactive controls nested inside `<Label>`.
 */
export function evaluateUiLabelHygiene(filePath: string, sourceText: string): string[] {
  const sourceFile = parseSourceFile(filePath, sourceText);
  const violations: string[] = [];

  function visit(node: ts.Node): void {
    if (ts.isJsxSelfClosingElement(node)) {
      const tagName = node.tagName.getText(sourceFile);
      const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
      if (tagName === "label") {
        violations.push(`raw label element at line ${line}`);
      } else if (tagName === "Label" && !hasJsxAttribute(node.attributes, "htmlFor")) {
        violations.push(`Label missing htmlFor at line ${line}`);
      }
    } else if (ts.isJsxElement(node)) {
      const opening = node.openingElement;
      const tagName = opening.tagName.getText(sourceFile);
      const line = sourceFile.getLineAndCharacterOfPosition(opening.getStart(sourceFile)).line + 1;

      if (tagName === "label") {
        violations.push(`raw label element at line ${line}`);
      } else if (tagName === "Label") {
        if (!hasJsxAttribute(opening.attributes, "htmlFor")) {
          violations.push(`Label missing htmlFor at line ${line}`);
        }
        const nestedViolation = containsNestedDisallowedTag(node, line, sourceFile);
        if (nestedViolation) {
          violations.push(`nested ${nestedViolation} inside Label`);
        }
      }
    }

    ts.forEachChild(node, visit);
  }

  visit(sourceFile);
  return violations;
}

/**
 * Inspects a TypeScript or TSX source string for raw HTML table, button, input, select,
 * and textarea elements that bypass shadcn `src/shared/ui/*` primitives.
 */
export function evaluatePrimitiveHygiene(filePath: string, sourceText: string): string[] {
  const sourceFile = parseSourceFile(filePath, sourceText);
  const violations: string[] = [];

  function visit(node: ts.Node): void {
    if (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) {
      const tagName = node.tagName.getText(sourceFile);
      if (FORBIDDEN_RAW_ELEMENTS.has(tagName)) {
        const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
        violations.push(`raw ${tagName} element at line ${line}`);
      }
    }
    ts.forEachChild(node, visit);
  }

  visit(sourceFile);
  return violations;
}

/**
 * Rejects heavy DOM mount test imports (`happy-dom`, `react-dom/client`) in unit tests.
 */
export function evaluateDomMountTestHygiene(relativePath: string, sourceText: string): string[] {
  if (
    !relativePath.endsWith(".spec.ts") &&
    !relativePath.endsWith(".spec.tsx") &&
    !relativePath.endsWith(".test.ts") &&
    !relativePath.endsWith(".test.tsx")
  ) {
    return [];
  }

  const sourceFile = parseSourceFile(relativePath, sourceText);
  const violations: string[] = [];

  for (const statement of sourceFile.statements) {
    if (ts.isImportDeclaration(statement) && ts.isStringLiteral(statement.moduleSpecifier)) {
      const specifier = statement.moduleSpecifier.text;
      if (specifier === "happy-dom" || specifier === "react-dom/client") {
        const line = sourceFile.getLineAndCharacterOfPosition(statement.getStart()).line + 1;
        violations.push(
          `Forbidden DOM mount import "${specifier}" at line ${line} (unit-test pure logic/stores only)`,
        );
      }
    }
  }

  return violations;
}

export function evaluateFocusRingHygiene(sourceText: string): string[] {
  const violations: string[] = [];
  const lines = sourceText.split(/\r?\n/);

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const lineNum = i + 1;
    if (
      /\bfocus-visible:outline-none\b/.test(line) &&
      !/\bfocus-visible:ring-(?!0\b)/.test(line) &&
      !hasPrecedingAllowance(sourceText, lineNum, "hygiene-allow: parent-focus-within")
    ) {
      violations.push(`focus-visible:outline-none without replacement ring at line ${lineNum}`);
    }
    if (
      /\bfocus-visible:ring-0\b/.test(line) &&
      !hasPrecedingAllowance(sourceText, lineNum, "hygiene-allow: parent-focus-within")
    ) {
      violations.push(
        `focus-visible:ring-0 without parent-focus-within allowance at line ${lineNum}`,
      );
    }
  }

  return violations;
}

export function evaluateMotionHygiene(sourceText: string): string[] {
  const violations: string[] = [];
  const lines = sourceText.split(/\r?\n/);

  for (let i = 0; i < lines.length; i++) {
    if (/\btransition-all\b/.test(lines[i] ?? "")) {
      violations.push(`transition-all at line ${i + 1}`);
    }
  }

  return violations;
}

export function evaluateTokenHygiene(sourceText: string): string[] {
  const violations: string[] = [];
  const lines = sourceText.split(/\r?\n/);

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    for (const rule of FORBIDDEN_TOKEN_BYPASSES) {
      if (rule.pattern.test(line)) {
        violations.push(`${rule.label} at line ${i + 1}`);
      }
    }
  }

  return violations;
}

export function evaluateIconButtonA11y(filePath: string, sourceText: string): string[] {
  const sourceFile = parseSourceFile(filePath, sourceText);
  const violations: string[] = [];

  function checkElement(opening: ts.JsxOpeningLikeElement, fullText: string): void {
    if (opening.tagName.getText(sourceFile) !== "Button") return;
    const size = getJsxStringAttribute(opening.attributes, "size");
    if (!size || !size.startsWith("icon")) return;
    const hasName =
      hasJsxAttribute(opening.attributes, "aria-label") ||
      hasJsxAttribute(opening.attributes, "aria-labelledby") ||
      fullText.includes("sr-only");
    if (!hasName) {
      const line = sourceFile.getLineAndCharacterOfPosition(opening.getStart(sourceFile)).line + 1;
      violations.push(`icon Button (size="${size}") missing aria-label at line ${line}`);
    }
  }

  function visit(node: ts.Node): void {
    if (ts.isJsxSelfClosingElement(node)) {
      checkElement(node, node.getText(sourceFile));
    } else if (ts.isJsxElement(node)) {
      checkElement(node.openingElement, node.getText(sourceFile));
    }
    ts.forEachChild(node, visit);
  }

  visit(sourceFile);
  return violations;
}

export function evaluateClickableSemantics(filePath: string, sourceText: string): string[] {
  const sourceFile = parseSourceFile(filePath, sourceText);
  const violations: string[] = [];

  function visit(node: ts.Node): void {
    if (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) {
      const tagName = node.tagName.getText(sourceFile);
      if (
        FORBIDDEN_CLICKABLE_NON_INTERACTIVE.has(tagName) &&
        hasJsxAttribute(node.attributes, "onClick") &&
        !hasJsxAttribute(node.attributes, "role")
      ) {
        const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
        if (!hasPrecedingAllowance(sourceText, line, "hygiene-allow: focus-delegate")) {
          violations.push(
            `clickable <${tagName} onClick> without semantic control at line ${line}`,
          );
        }
      }
    }
    ts.forEachChild(node, visit);
  }

  visit(sourceFile);
  return violations;
}

const GROUP_LABEL_PARENTS: Record<string, readonly string[]> = {
  DropdownMenuLabel: ["DropdownMenuGroup", "DropdownMenuRadioGroup"],
  ContextMenuLabel: ["ContextMenuGroup", "ContextMenuRadioGroup"],
  SelectLabel: ["SelectGroup"],
};

export function evaluateGroupLabelHygiene(filePath: string, sourceText: string): string[] {
  const sourceFile = parseSourceFile(filePath, sourceText);
  const violations: string[] = [];

  function visit(node: ts.Node, openGroups: readonly string[]): void {
    if (ts.isJsxElement(node)) {
      const tagName = node.openingElement.tagName.getText(sourceFile);
      const requiredGroups = GROUP_LABEL_PARENTS[tagName];
      if (requiredGroups && !requiredGroups.some((group) => openGroups.includes(group))) {
        const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
        violations.push(
          `<${tagName}> must be nested inside <${requiredGroups.join("> or <")}> at line ${line}`,
        );
      }
      const nextGroups = [...openGroups, tagName];
      for (const child of node.children) {
        visit(child, nextGroups);
      }
      return;
    }

    if (ts.isJsxSelfClosingElement(node)) {
      const tagName = node.tagName.getText(sourceFile);
      const requiredGroups = GROUP_LABEL_PARENTS[tagName];
      if (requiredGroups && !requiredGroups.some((group) => openGroups.includes(group))) {
        const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
        violations.push(
          `<${tagName}> must be nested inside <${requiredGroups.join("> or <")}> at line ${line}`,
        );
      }
    }

    ts.forEachChild(node, (child) => visit(child, openGroups));
  }

  visit(sourceFile, []);
  return violations;
}

function toPosixRelative(file: string): string {
  return path.relative(DESKTOP_ROOT, file).split(path.sep).join("/");
}

describe("Desktop UI Primitives Hygiene", () => {
  describe("evaluateUiLabelHygiene", () => {
    it("rejects raw lowercase label tags, unbound Label elements, and nested controls", () => {
      const rawTagResult = evaluateUiLabelHygiene(
        "sample.tsx",
        `<label htmlFor="q">Search</label>`,
      );
      const unboundWrapperResult = evaluateUiLabelHygiene(
        "sample.tsx",
        `<Label className="flex"><Input id="q" /><Button type="submit">Go</Button></Label>`,
      );

      expect(rawTagResult).toEqual(["raw label element at line 1"]);
      expect(unboundWrapperResult).toEqual([
        "Label missing htmlFor at line 1",
        "nested Input at line 1 inside Label",
      ]);
    });

    it("allows shared Label bound via htmlFor with Checkbox and external Input controls", () => {
      const violations = evaluateUiLabelHygiene(
        "valid.tsx",
        `<>
          <Label htmlFor="q" className="sr-only">Search</Label>
          <div><Input id="q" /><Button type="submit">Go</Button></div>
          <Label htmlFor="agree"><Checkbox id="agree" /><span>Accept</span></Label>
        </>`,
      );

      expect(violations).toEqual([]);
    });
  });

  describe("evaluatePrimitiveHygiene", () => {
    it("rejects raw table, textarea, input, select, and button tags while ignoring JSX components", () => {
      const violations = evaluatePrimitiveHygiene(
        "sample.tsx",
        `<div>
          <Input placeholder="OK" />
          <table><tbody><tr><td>Bad</td></tr></tbody></table>
          <textarea rows={3} />
          <button type="button">Raw</button>
        </div>`,
      );

      expect(violations).toEqual([
        "raw table element at line 3",
        "raw tbody element at line 3",
        "raw tr element at line 3",
        "raw td element at line 3",
        "raw textarea element at line 4",
        "raw button element at line 5",
      ]);
    });
  });

  describe("unslop regression evaluators", () => {
    it("rejects stripped focus rings, transition-all, token bypasses, unlabeled icon buttons, and clickable divs", () => {
      expect(evaluateFocusRingHygiene(`className="focus-visible:outline-none"`)).toHaveLength(1);
      expect(
        evaluateFocusRingHygiene(
          `// hygiene-allow: parent-focus-within\nclassName="focus-visible:ring-0"`,
        ),
      ).toEqual([]);
      expect(evaluateMotionHygiene(`className="transition-all duration-150"`)).toEqual([
        "transition-all at line 1",
      ]);
      expect(
        evaluateTokenHygiene(
          `className="bg-red-600 bg-[#fafafa] font-mono hover:bg-white/5 text-[hsl(var(--online))]"`,
        ),
      ).toHaveLength(6);
      expect(evaluateIconButtonA11y("sample.tsx", `<Button size="icon-sm"><X /></Button>`)).toEqual(
        ['icon Button (size="icon-sm") missing aria-label at line 1'],
      );
      expect(
        evaluateIconButtonA11y(
          "sample.tsx",
          `<Button size="icon-sm" aria-label="Đóng"><X /></Button>`,
        ),
      ).toEqual([]);
      expect(
        evaluateClickableSemantics(
          "sample.tsx",
          `<div onClick={open}>Row</div><img onClick={zoom} />`,
        ),
      ).toEqual([
        "clickable <div onClick> without semantic control at line 1",
        "clickable <img onClick> without semantic control at line 1",
      ]);
      expect(
        evaluateGroupLabelHygiene(
          "sample.tsx",
          `<DropdownMenuContent><DropdownMenuLabel>Title</DropdownMenuLabel></DropdownMenuContent>`,
        ),
      ).toEqual([
        "<DropdownMenuLabel> must be nested inside <DropdownMenuGroup> or <DropdownMenuRadioGroup> at line 1",
      ]);
      expect(
        evaluateGroupLabelHygiene(
          "sample.tsx",
          `<DropdownMenuContent><DropdownMenuGroup><DropdownMenuLabel>Title</DropdownMenuLabel></DropdownMenuGroup></DropdownMenuContent>`,
        ),
      ).toEqual([]);
    });
  });

  describe("desktop UI sources", () => {
    it("rejects raw label tags and nested wrapper Labels across feature sources", () => {
      const violations: string[] = [];

      for (const file of collectSourceFiles(path.join(DESKTOP_ROOT, SRC_ROOT))) {
        const rel = toPosixRelative(file);
        if (rel.startsWith(SHARED_UI_PREFIX)) continue;

        const fileViolations = evaluateUiLabelHygiene(file, fs.readFileSync(file, "utf8"));
        for (const violation of fileViolations) {
          violations.push(`${rel}: ${violation}`);
        }
      }

      expect(violations).toEqual([]);
    });

    it("rejects raw HTML button, input, select, textarea, and table tags outside src/shared/ui", () => {
      const violations: string[] = [];

      for (const file of collectSourceFiles(path.join(DESKTOP_ROOT, SRC_ROOT))) {
        const rel = toPosixRelative(file);
        if (rel.startsWith(SHARED_UI_PREFIX)) continue;

        const fileViolations = evaluatePrimitiveHygiene(file, fs.readFileSync(file, "utf8"));
        for (const violation of fileViolations) {
          violations.push(`${rel}: ${violation}`);
        }
      }

      expect(violations).toEqual([]);
    });

    it("rejects happy-dom or react-dom/client mount imports in unit tests", () => {
      const violations: string[] = [];

      for (const file of collectSourceFiles(path.join(DESKTOP_ROOT, SRC_ROOT))) {
        const rel = toPosixRelative(file);
        const fileViolations = evaluateDomMountTestHygiene(rel, fs.readFileSync(file, "utf8"));
        for (const violation of fileViolations) {
          violations.push(`${rel}: ${violation}`);
        }
      }

      expect(violations).toEqual([]);
    });

    it("rejects stripped focus rings, transition-all, token bypasses, unlabeled icon buttons, and clickable divs", () => {
      const violations: string[] = [];

      for (const file of collectSourceFiles(path.join(DESKTOP_ROOT, SRC_ROOT))) {
        const rel = toPosixRelative(file);
        if (rel.endsWith(".test.ts") || rel.endsWith(".test.tsx")) continue;
        const text = fs.readFileSync(file, "utf8");

        for (const v of evaluateFocusRingHygiene(text)) violations.push(`${rel}: ${v}`);
        for (const v of evaluateMotionHygiene(text)) violations.push(`${rel}: ${v}`);
        for (const v of evaluateTokenHygiene(text)) violations.push(`${rel}: ${v}`);
        if (rel.startsWith(FEATURES_PREFIX)) {
          for (const v of evaluateIconButtonA11y(file, text)) violations.push(`${rel}: ${v}`);
          for (const v of evaluateClickableSemantics(file, text)) violations.push(`${rel}: ${v}`);
          for (const v of evaluateGroupLabelHygiene(file, text)) violations.push(`${rel}: ${v}`);
        }
      }

      expect(violations).toEqual([]);
    });
  });
});
