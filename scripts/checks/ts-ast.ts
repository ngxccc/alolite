import ts from "typescript";

const MAX_TS_CACHE_ENTRIES = 512;
const TS_PARSE_CACHE = new Map<string, ts.SourceFile>();

export function parseTsSource(filePath: string, source: string): ts.SourceFile {
  const lower = filePath.toLowerCase();
  const scriptKind =
    lower.endsWith(".tsx") || lower.endsWith(".jsx")
      ? ts.ScriptKind.TSX
      : lower.endsWith(".js") || lower.endsWith(".mjs") || lower.endsWith(".cjs")
        ? ts.ScriptKind.JS
        : ts.ScriptKind.TS;
  const cacheKey = `${scriptKind}:${source}`;
  const cached = TS_PARSE_CACHE.get(cacheKey);
  if (cached) {
    return cached;
  }
  const sf = ts.createSourceFile(filePath, source, ts.ScriptTarget.Latest, true, scriptKind);
  if (TS_PARSE_CACHE.size >= MAX_TS_CACHE_ENTRIES) {
    TS_PARSE_CACHE.clear();
  }
  TS_PARSE_CACHE.set(cacheKey, sf);
  return sf;
}

export function lineOf(sf: ts.SourceFile, node: ts.Node): number {
  return sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1;
}

export function lineOfPos(sf: ts.SourceFile, pos: number): number {
  return sf.getLineAndCharacterOfPosition(pos).line + 1;
}

export function walkTsAst(node: ts.Node, visitor: (node: ts.Node) => boolean | void): void {
  if (visitor(node) === false) {
    return;
  }
  ts.forEachChild(node, (child) => {
    walkTsAst(child, visitor);
  });
}

export interface ModuleSpecifierMatch {
  specifier: string;
  line: number;
  node: ts.StringLiteral;
}

export function getModuleSpecifiers(sf: ts.SourceFile): ModuleSpecifierMatch[] {
  const matches: ModuleSpecifierMatch[] = [];
  walkTsAst(sf, (node) => {
    if (
      (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      matches.push({
        specifier: node.moduleSpecifier.text,
        line: lineOf(sf, node.moduleSpecifier),
        node: node.moduleSpecifier,
      });
      return;
    }
    if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments.length >= 1
    ) {
      const firstArg = node.arguments[0];
      if (firstArg && ts.isStringLiteral(firstArg)) {
        matches.push({
          specifier: firstArg.text,
          line: lineOf(sf, firstArg),
          node: firstArg,
        });
      }
      return;
    }
    if (
      ts.isImportTypeNode(node) &&
      ts.isLiteralTypeNode(node.argument) &&
      ts.isStringLiteral(node.argument.literal)
    ) {
      matches.push({
        specifier: node.argument.literal.text,
        line: lineOf(sf, node.argument.literal),
        node: node.argument.literal,
      });
    }
  });
  return matches;
}

export function getPropertyNameText(name: ts.PropertyName): string | null {
  if (
    ts.isIdentifier(name) ||
    ts.isStringLiteral(name) ||
    ts.isNumericLiteral(name) ||
    ts.isNoSubstitutionTemplateLiteral(name)
  ) {
    return name.text;
  }
  return null;
}

export function isExportedNode(node: ts.Node): boolean {
  if (!ts.canHaveModifiers(node)) {
    return false;
  }
  const modifiers = ts.getModifiers(node);
  return Boolean(modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword));
}

export interface TsCommentLine {
  line: number;
  raw: string;
  body: string;
}

export function extractTsCommentLines(filePath: string, source: string): TsCommentLine[] {
  const sf = parseTsSource(filePath, source);
  const rangesByPos = new Map<number, ts.CommentRange>();

  const collectAt = (pos: number, leading: boolean) => {
    const ranges = leading
      ? ts.getLeadingCommentRanges(source, pos)
      : ts.getTrailingCommentRanges(source, pos);
    if (!ranges) return;
    for (const r of ranges) {
      if (!rangesByPos.has(r.pos)) {
        rangesByPos.set(r.pos, r);
      }
    }
  };

  const walkTokens = (node: ts.Node) => {
    collectAt(node.pos, true);
    collectAt(node.end, false);
    for (const child of node.getChildren(sf)) {
      walkTokens(child);
    }
  };
  walkTokens(sf);

  const sortedRanges = Array.from(rangesByPos.values()).toSorted((a, b) => a.pos - b.pos);
  const out: TsCommentLine[] = [];

  for (const range of sortedRanges) {
    const text = source.slice(range.pos, range.end);
    const startLine = lineOfPos(sf, range.pos);
    if (range.kind === ts.SyntaxKind.SingleLineCommentTrivia) {
      const raw = text.trim();
      const body = raw.startsWith("///") ? raw.slice(3).trim() : raw.slice(2).trim();
      out.push({ line: startLine, raw, body });
    } else {
      const splitLines = text.split(/\r?\n/);
      for (let idx = 0; idx < splitLines.length; idx += 1) {
        const rawLine = (splitLines[idx] ?? "").trim();
        let body = rawLine;
        if (idx === 0 && body.startsWith("/*")) {
          body = body.replace(/^\/\*+/, "");
        }
        if (idx === splitLines.length - 1 && body.endsWith("*/")) {
          body = body.slice(0, -2);
        }
        body = body.trim();
        if (idx > 0 && (body.startsWith("* ") || body === "*")) {
          body = body.slice(1).trim();
        }
        out.push({ line: startLine + idx, raw: rawLine, body });
      }
    }
  }

  return out;
}
