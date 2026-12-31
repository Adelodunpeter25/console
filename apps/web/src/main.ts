import { mount } from "svelte";
import App from "./App.svelte";
import { initApp } from "./app.ts";
import { openStorage } from "./lib/core/storage/idb.ts";

const target = document.getElementById("app");
if (!target) throw new Error("index.html has no #app element");

// IndexedDB is async; load what the account and workspace saved before mounting.
const storage = await openStorage();
initApp(storage);

export default mount(App, { target });
