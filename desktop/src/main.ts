import { mount } from "svelte";
import "./theme.css";
import App from "./App.svelte";

document.documentElement.dataset.platform = navigator.userAgent.includes("Mac") ? "mac" : "linux";
mount(App, { target: document.getElementById("app")! });
