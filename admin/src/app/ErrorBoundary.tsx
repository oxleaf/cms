import { Component, type ReactNode } from "react";
import { t } from "../i18n";

interface Props {
  children: ReactNode;
}

interface State {
  failed: boolean;
  attempt: number;
}

/** Catches a rendering error of the screen: shows `error.crash` and "Try again", which remounts it. */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { failed: false, attempt: 0 };

  static getDerivedStateFromError(): Partial<State> {
    return { failed: true };
  }

  override componentDidCatch(error: unknown): void {
    console.error(error);
  }

  override render(): ReactNode {
    if (this.state.failed) {
      return (
        <Crash
          onRetry={() => {
            this.setState((state) => ({ failed: false, attempt: state.attempt + 1 }));
          }}
        />
      );
    }
    return <ErrorBoundaryChild key={this.state.attempt}>{this.props.children}</ErrorBoundaryChild>;
  }
}

function ErrorBoundaryChild({ children }: { children: ReactNode }) {
  return <>{children}</>;
}

/** The crash screen: the text of `error.crash`, with "Try again" when it can remount. */
export function Crash({ onRetry }: { onRetry?: () => void }) {
  return (
    <div role="alert">
      <p>{t("error.crash")}</p>
      {onRetry === undefined ? null : (
        <button type="button" onClick={onRetry}>
          {t("common.tryAgain")}
        </button>
      )}
    </div>
  );
}
