import { AnimateUIProvider } from "@animate-ui/react/provider";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { FrontendErrorBoundary } from "./components/frontend-error-boundary";
import { installFrontendErrorLogging } from "./lib/frontend-log";
import "./index.css";

installFrontendErrorLogging();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <FrontendErrorBoundary>
      <AnimateUIProvider tempo={0.9}>
        <App />
      </AnimateUIProvider>
    </FrontendErrorBoundary>
  </React.StrictMode>,
);
