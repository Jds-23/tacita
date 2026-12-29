import "@fontsource-variable/archivo/wdth.css";
import "@fontsource/spline-sans-mono/400.css";
import "../styles.css";
import { createRoot } from "react-dom/client";
import { Access } from "./access";
import { Link, findOpener } from "./link";
import { NoOpener, Popup } from "./Popup";

const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");
const opener = findOpener();
createRoot(root).render(opener ? <Popup link={new Link(opener)} access={new Access()} /> : <NoOpener />);
