import React from "react";
import ReactDOM from "react-dom/client";
import "../styles/global.css";
import "./jarvis.css";
import { Bar } from "./Bar";

window.addEventListener("contextmenu", (e) => {
  if (!(e.target as HTMLElement).closest("input")) e.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Bar />
  </React.StrictMode>,
);
