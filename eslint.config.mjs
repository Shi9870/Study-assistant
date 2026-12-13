// @ts-check
import js from "@eslint/js";
import tseslint from "typescript-eslint";

/** Ways to turn a string into HTML. */
const HTML_SINKS = [
  "innerHTML",
  "outerHTML",
  "insertAdjacentHTML",
  "srcdoc",
  "createContextualFragment",
  "parseFromString",
];
const AS_TEXT = "Show text with textContent; never parse it as HTML.";

export default tseslint.config(
  {
    ignores: [
      ".tools/",
      "**/node_modules/",
      "**/dist/",
      "extension/build/",
      "app/src-tauri/target/",
      "app/src-tauri/gen/",
    ],
  },
  js.configs.recommended,
  tseslint.configs.recommended,
  {
    files: ["**/*.mjs"],
    languageOptions: {
      globals: { console: "readonly", process: "readonly", URL: "readonly" },
    },
  },
  {
    rules: {
      // Unused names are already errors in tsc (noUnusedLocals / noUnusedParameters).
      "@typescript-eslint/no-unused-vars": ["error", { argsIgnorePattern: "^_" }],
    },
  },
  {
    // Safety: text the user typed or imported is shown with textContent, never
    // parsed as HTML, and no string is ever run as code.
    // no-implied-eval only checks timers it knows are the global ones.
    languageOptions: {
      globals: {
        window: "readonly",
        globalThis: "readonly",
        self: "readonly",
        setTimeout: "readonly",
        setInterval: "readonly",
      },
    },
    rules: {
      "no-eval": "error",
      "no-implied-eval": "error",
      "no-new-func": "error",
      "no-restricted-properties": [
        "error",
        ...HTML_SINKS.map((property) => ({ property, message: AS_TEXT })),
        { object: "document", property: "write", message: AS_TEXT },
        { object: "document", property: "writeln", message: AS_TEXT },
      ],
      "no-restricted-syntax": [
        "error",
        {
          selector: `MemberExpression[computed=true][property.value=/^(${HTML_SINKS.join("|")})$/]`,
          message: AS_TEXT,
        },
        {
          selector: "NewExpression[callee.name='DOMParser']",
          message: AS_TEXT,
        },
        {
          selector:
            "CallExpression[callee.property.name='setAttribute'][arguments.0.value=/^(srcdoc|on.*)$/i]",
          message: "No inline handlers or srcdoc: use addEventListener and textContent.",
        },
      ],
    },
  },
);
