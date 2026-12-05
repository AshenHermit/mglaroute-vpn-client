import React from "react";

import { logFrontendError } from "../lib/frontend-log";

type Props = { children: React.ReactNode };
type State = { failed: boolean };

/** Last-resort UI boundary: logs a sanitized summary, never renders error text. */
export class FrontendErrorBoundary extends React.Component<Props, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  componentDidCatch(error: unknown, _info: React.ErrorInfo): void {
    logFrontendError(error);
  }

  render(): React.ReactNode {
    if (this.state.failed) {
      return (
        <div role="alert" className="p-6 text-sm">
          Something went wrong. Restart the app.
        </div>
      );
    }
    return this.props.children;
  }
}
