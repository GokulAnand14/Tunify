import { mount } from "svelte";
import "@tunify/ui/app.css";
import "./mobile.css";
import App from "@tunify/ui/App.svelte";
import { configureTunifyTransport } from "@tunify/ui/bridge";
import { createCapacitorTransport } from "./lib/capacitorTransport";

configureTunifyTransport(createCapacitorTransport());

const app = mount(App, {
  target: document.getElementById("app")!,
});

export default app;
