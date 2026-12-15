import { mount } from "svelte";
import "@tunify/ui/app.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";
import { createWebTransport } from "@tunify/ui/webTransport";

configureTunifyTransport(createWebTransport());

const app = mount(App, {
  target: document.getElementById("app")!,
});

export default app;
