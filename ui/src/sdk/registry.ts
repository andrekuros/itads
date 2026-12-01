// UI plugin registry. Built-in pages register here exactly like external
// plugins do, so the shell knows nothing about any specific page.
import { signal } from "@preact/signals";
import type { ComponentType } from "preact";

export interface PageDef {
  id: string;
  title: string;
  /** Lower comes first in the tab bar (built-ins use 10, 20, …). */
  order?: number;
  /** Built-in pages: a Preact component. */
  component?: ComponentType;
  /** External pages: draw into `el`, return a cleanup function. Framework-free. */
  mount?: (el: HTMLElement, sdk: any) => void | (() => void);
  /** Plugin that registered it (shown in the Plugins page). */
  plugin?: string;
}

/** A tab on the Fly page's side panel (next to Actions / Messages / Status). */
export interface FlyTabDef {
  id: string;
  title: string;
  component?: ComponentType;
  mount?: (el: HTMLElement, sdk: any) => void | (() => void);
  plugin?: string;
}

export const pages = signal<PageDef[]>([]);
export const flyTabs = signal<FlyTabDef[]>([]);

export function registerPage(p: PageDef) {
  pages.value = [...pages.value.filter((x) => x.id !== p.id), p].sort((a, b) => (a.order ?? 100) - (b.order ?? 100));
}

export function registerFlyTab(t: FlyTabDef) {
  flyTabs.value = [...flyTabs.value.filter((x) => x.id !== t.id), t];
}
