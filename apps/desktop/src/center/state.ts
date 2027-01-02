import type { ReactNode } from "react";
// The window's shared state, and the shapes its pages and sidebar use.
import type { pane, PaneTarget } from "../bar/pane.ts";

/// A page of the window, as `go` opens it: what the pane shows.
export interface Location { target: PaneTarget }

/// A page's header: its title and line, and buttons beside them. `chat` is the
/// chat the title renames, null when the title is fixed.
export interface ViewHead { title: string; sub: string; tools: ReactNode; chat: string | null }

/// A chat in the sidebar.
export type ChatItem = Awaited<ReturnType<typeof pane.chatRows>>[number];

export const state = {
  /// Signed in to an account: chats, memories and the rest of the assistant.
  subscribed: false,
};

/// A button at the right of a group's heading.
export interface HeadAction {
  label: string;
  icon: "new" | "archive" | "link";
  pressed: boolean;
  run(): void;
}

export interface GroupHead {
  title: string;
  onTitle: (() => void) | null;
  /// Whether the title leads back from a sub-list.
  back: boolean;
  actions: HeadAction[];
}

/// A sidebar group.
export interface SidebarGroup<T> {
  order: number;
  head(): GroupHead;
  load(): Promise<T[] | null>;
  key(item: T): string;
  render(item: T): ReactNode;
  /// The heading an item sits under, shown where it changes; null for none.
  section(item: T): string | null;
  /// What an empty group says; nothing leaves it out.
  empty: (() => string) | null;
}

export interface GroupSlot<T> extends SidebarGroup<T> {
  items: T[] | null;
  loading: boolean;
  again: boolean;
}

export const groups = new Map<string, GroupSlot<unknown>>();
