export type RichTextNode =
  | { kind: "text"; text: string }
  | { kind: "link"; text: string; url: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; children: RichTextNode[] }
  | { kind: "em"; children: RichTextNode[] }
  | { kind: "underline"; children: RichTextNode[] }
  | { kind: "strike"; children: RichTextNode[] }
  | { kind: "size"; sizePx: number; children: RichTextNode[] }
  | { kind: "color"; color: string; children: RichTextNode[] };
