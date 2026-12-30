import "@fontsource-variable/archivo/wdth.css";
import "@fontsource/spline-sans-mono/400.css";
import "../styles.css";
import { createRoot } from "react-dom/client";
import { Access } from "./access";
import { Link, findOpener } from "./link";
import { NoOpener, Popup } from "./Popup";

const container = document.getElementById("root");
if (!container) throw new Error("the page has no root element");
const root = createRoot(container);
const opener = findOpener();
root.render(opener ? <Popup source={new Link(opener)} access={new Access()} /> : <NoOpener />);
