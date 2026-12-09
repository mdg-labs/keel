import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  // bindings.gen.ts is generator output (scripts/check-bindings.sh); tsc still typechecks it.
  { ignores: ["dist", "src-tauri", "src/lib/bindings.gen.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  reactHooks.configs.flat.recommended,
  {
    files: ["src/**/*.{ts,tsx}"],
    languageOptions: { globals: globals.browser },
  },
  {
    files: ["*.ts", "*.js"],
    languageOptions: { globals: globals.node },
  },
);
