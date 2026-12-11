import { ThemeProvider } from "@/components/theme-provider";
import { AnchoredToastProvider, ToastProvider } from "@/components/ui/toast";
import { WorkspaceScreen } from "@/features/workspace/workspace-screen";

function App() {
  return (
    <ThemeProvider>
      <ToastProvider>
        <AnchoredToastProvider>
          {/* Own stacking context so Base UI portals (dialogs, menus, toasts) sit above the page. */}
          <div className="relative isolate flex min-h-svh flex-col">
            <WorkspaceScreen />
          </div>
        </AnchoredToastProvider>
      </ToastProvider>
    </ThemeProvider>
  );
}

export default App;
