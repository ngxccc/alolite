export type AnnotationTool =
  | "select"
  | "pen"
  | "highlighter"
  | "rect"
  | "ellipse"
  | "arrow"
  | "blur"
  | "text"
  | "callout"
  | "crop";

export interface Point {
  readonly x: number;
  readonly y: number;
}

export interface Size {
  readonly width: number;
  readonly height: number;
}

export interface NormalizedRect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export type AnnotationOp =
  | {
      readonly kind: "pen";
      readonly points: readonly Point[];
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "highlighter";
      readonly points: readonly Point[];
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "rect";
      readonly rect: NormalizedRect;
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "ellipse";
      readonly rect: NormalizedRect;
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "arrow";
      readonly from: Point;
      readonly to: Point;
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "blur";
      readonly rect: NormalizedRect;
      readonly blockSize: number;
    }
  | {
      readonly kind: "text";
      readonly position: Point;
      readonly text: string;
      readonly color: string;
      readonly fontSize: number;
    }
  | {
      readonly kind: "callout";
      readonly position: Point;
      readonly number: number;
      readonly color: string;
      readonly size: number;
    };

export interface AnnotationHistory {
  readonly past: readonly AnnotationOp[];
  readonly future: readonly AnnotationOp[];
}
