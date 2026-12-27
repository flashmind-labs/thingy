import { Menu, MenuItem } from "react-aria-components";
import type { MenuItem as Item } from "./menu.ts";

/// The menu of `items`, numbered in order.
export function ContextMenu({ title, items, choose }: { title: string; items: readonly Item[]; choose(index: number): void }) {
  return <><span className="lbl">{title}</span><Menu aria-label={title} autoFocus="first" onAction={key => choose(Number(key))}>
    {items.map((item, index) => <MenuItem id={String(index)} key={index} textValue={item.label} isDisabled={!!item.disabled} className={item.warn ? "warn" : ""}>{item.label}</MenuItem>)}
  </Menu></>;
}
