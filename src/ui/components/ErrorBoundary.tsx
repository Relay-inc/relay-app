import { Component, type ReactNode } from "react";

/** What it wraps drawn, or `fallback` when that throws while drawing: without one, React takes the whole window away.
 *  A class, because React has no hook for it. */
export class ErrorBoundary extends Component<
  { children: ReactNode; fallback: (error: string) => ReactNode },
  { error: string | null }
> {
  override state = { error: null };
  static getDerivedStateFromError = (e: unknown) => ({ error: String(e) });
  override render() {
    return this.state.error === null ? this.props.children : this.props.fallback(this.state.error);
  }
}
