import React from "react";
import ReactDOM from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import App from "./App";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { followSystemTheme } from "./lib/theme";
import "./App.css";

followSystemTheme();

const queryClient = new QueryClient({
  defaultOptions: {
    // Data is local; a failed command fails for a reason worth showing at once.
    queries: { retry: false },
  },
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <QueryClientProvider client={queryClient}>
      <TooltipProvider delayDuration={500}>
        <App />
        <Toaster position="bottom-right" offset={36} />
      </TooltipProvider>
    </QueryClientProvider>
  </React.StrictMode>,
);
