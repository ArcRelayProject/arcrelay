import { mount } from "svelte";
import TrayTransfer from "./TrayTransfer.svelte";
import "../fonts.css";
import "../styles/base.css";
import "./tray-transfer.css";
import { installFrontendLogging } from "../logging";
import { installVisualPreviewReadiness } from "../visualPreview";

installFrontendLogging();
document.documentElement.classList.add("tray-preview");
const { port } = await import("./preview");
mount(TrayTransfer, { target: document.getElementById("app")!, props: { port } });
installVisualPreviewReadiness();
