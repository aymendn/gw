import { lazy, Suspense, type ComponentProps } from "react";

const load = () => import("./CodeEditor");
const Lazy = lazy(load);

/** Fetch the editor ahead of time, so opening one is instant. */
export const preloadEditor = () => { load(); };

export function Code(props: ComponentProps<typeof Lazy>) {
  return (
    <Suspense fallback={<div className="min-h-0 flex-1" />}>
      <Lazy {...props} />
    </Suspense>
  );
}
