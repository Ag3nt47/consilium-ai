import type { ReactNode } from "react";

/** What a list says while there is nothing in it: what would be here, and the way to get it. */
export function EmptyState({ title, action, children }: { title: ReactNode; action?: ReactNode; children?: ReactNode }) {
  return (
    <div className="kit kit-empty" role="status">
      <strong>{title}</strong>
      {children && <p>{children}</p>}
      {action && <div className="kit-row">{action}</div>}
    </div>
  );
}
