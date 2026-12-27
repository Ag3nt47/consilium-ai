// A panel whose code is read when it is first opened, so that the window itself starts sooner.
// Its styles stay with the window (App.tsx imports them), which keeps their order the same.
import { lazy, Suspense, type ComponentType } from "react";

export function later<Props extends object>(load: () => Promise<ComponentType<Props>>) {
  const Panel = lazy(async () => ({ default: await load() as ComponentType<object> }));
  return function Later(props: Props) {
    return <Suspense fallback={null}><Panel {...props} /></Suspense>;
  };
}
