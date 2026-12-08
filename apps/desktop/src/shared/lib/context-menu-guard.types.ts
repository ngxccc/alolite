export type RectLike = {
  left: number;
  right: number;
  top: number;
  bottom: number;
};

export type SelectionRangeLike = {
  getClientRects?: () => ArrayLike<RectLike>;
};

export type SelectionLike = {
  isCollapsed?: boolean;
  rangeCount?: number;
  toString: () => string;
  getRangeAt?: (index: number) => SelectionRangeLike;
  containsNode?: (node: Node, allowPartialContainment?: boolean) => boolean;
};

export type ContextMenuEventLike = Pick<MouseEvent, "defaultPrevented" | "target"> &
  Partial<Pick<MouseEvent, "clientX" | "clientY">>;
