import type { ReactNode } from "react";
import { Button, Menu, MenuItem, MenuTrigger, Popover } from "react-aria-components";
import { Icon } from "./icons.tsx";
import { useDialogRef } from "./parts.ts";

/// One choice in a single-choice dropdown.
export interface DropdownOption<K extends string> {
  id: K;
  label: string;
}

/// A single choice, opened from a compact toolbar button.
export interface DropdownProps<K extends string> {
  label: string;
  options: readonly DropdownOption<K>[];
  value: K;
  onChange(value: K): void;
  /// Highlights the trigger when narrowed from its default choice.
  active?: boolean;
  icon?: ReactNode;
  placement?: "bottom start" | "bottom end";
  disabled?: boolean;
  className?: string;
}

export function Dropdown<K extends string>({
  label,
  options,
  value,
  onChange,
  active = false,
  icon = null,
  placement = "bottom end",
  disabled = false,
  className,
}: DropdownProps<K>) {
  const dialog = useDialogRef<HTMLDivElement>();
  const selected = options.find(option => option.id === value);
  const shown = selected?.label ?? label;
  const choose = (key: string | number) => {
    const option = options.find(item => item.id === key);
    if (option) onChange(option.id);
  };

  return <MenuTrigger>
    <Button
      className={`dropdown-trigger dbtn quiet small${className ? ` ${className}` : ""}`}
      isDisabled={disabled}
      data-filtered={active || undefined}
      aria-label={`${label}: ${shown}`}
    >
      {icon}<span>{shown}</span><Icon name="caretDown" size={12} />
    </Button>
    <Popover ref={dialog} className="dropdown-popover" placement={placement} offset={6} containerPadding={8} data-keeps-escape="">
      <Menu className="dropdown-menu" aria-label={label} selectionMode="single" disallowEmptySelection selectedKeys={[value]} onAction={choose}>
        {options.map(option => (
          <MenuItem className="dropdown-option" id={option.id} key={option.id} textValue={option.label}>
            <span className="dropdown-check"><Icon name="check" size={12} /></span>
            <span className="dropdown-label">{option.label}</span>
          </MenuItem>
        ))}
      </Menu>
    </Popover>
  </MenuTrigger>;
}
