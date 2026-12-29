import "@fontsource-variable/archivo/wdth.css";
import "@fontsource/spline-sans-mono/400.css";
import "../styles.css";
import { createRoot } from "react-dom/client";
import { hasWalletConnect } from "../config";
import { Access } from "./access";
import { Link, findOpener, isFramed } from "./link";
import { NoOpener, Popup } from "./Popup";

const container = document.getElementById("root");
if (!container) throw new Error("the page has no root element");
const root = createRoot(container);
const opener = findOpener();
if (opener) {
  root.render(<Popup source={new Link(opener)} access={new Access()} />);
} else if (hasWalletConnect && !isFramed()) {
  const { createRemote } = await import("./remote");
  const remote = createRemote();
  root.render(<Popup source={remote} remote={remote} access={new Access()} />);
} else {
  root.render(<NoOpener />);
}
