import "@fontsource-variable/archivo/wdth.css";
import "@fontsource/spline-sans-mono/400.css";
import "./styles.css";
import { createRoot } from "react-dom/client";
import { Session } from "./session";
import { App } from "./ui/App";

if (__FIXTURE__) {
  const { installFixtureExtension } = await import("./fixture/extension");
  installFixtureExtension();
}

const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");
createRoot(root).render(<App session={new Session()} />);
