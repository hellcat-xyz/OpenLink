import type { IconSvgElement } from "@hugeicons/react";

/** A context-dependent palette command, e.g. pairing or device actions. */
export interface PaletteAction {
  id: string;
  group: string;
  icon: IconSvgElement;
  label: string;
  keywords?: string[];
  hint?: string;
  run: () => void | Promise<unknown>;
}

/** Commands that depend on live state. Extended as features land. */
export function usePaletteExtensions(): PaletteAction[] {
  return [];
}
