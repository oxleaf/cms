/// <reference types="vite/client" />

// The workspace's TypeScript compiles the scripts; the Vue compiler checks the single-file
// components when it builds them, and TypeScript sees each one as a component.
declare module "*.vue" {
  import type { DefineComponent } from "vue";

  const component: DefineComponent;
  export default component;
}
