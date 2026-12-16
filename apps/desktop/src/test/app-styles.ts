// The component tests see the app as a user does: the stylesheet places popups, hides the sidebar
// below the `md` breakpoint and sizes every row. Without it a Base UI positioner has no height
// rule and a popup can sit outside the viewport.
import "@/styles/globals.css";
