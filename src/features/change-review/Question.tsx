import { useEffect, useRef, type ComponentProps } from "react";
import { ApprovalRow } from "../kit";

/** An `ApprovalRow` that is brought into view with the keyboard on its last answer, the harmless one. */
export function Question(props: ComponentProps<typeof ApprovalRow>) {
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    row.current?.scrollIntoView({ block: "nearest" });
    row.current?.querySelector<HTMLButtonElement>("button:last-of-type")?.focus({ preventScroll: true });
  }, []);
  return <div ref={row}><ApprovalRow {...props} /></div>;
}
