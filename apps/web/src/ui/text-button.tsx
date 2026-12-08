import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";

type TextButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children"> & {
  children: ReactNode;
  ref?: Ref<HTMLButtonElement>;
};

export function TextButton({ children, ...buttonProps }: TextButtonProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      className="h-control-md flex-none rounded-control px-3 font-semibold transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none"
    >
      {children}
    </button>
  );
}
