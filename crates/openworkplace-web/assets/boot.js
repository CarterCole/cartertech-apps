// A file of its own because the Content-Security-Policy allows no inline script.
import init from "/openworkplace_web.js";

init().catch((error) => {
  const box = document.getElementById("boot") ?? document.body.appendChild(document.createElement("div"));
  box.setAttribute("role", "alert");
  box.className = "card";
  box.textContent = "OpenWorkplace could not start: " + (error?.message ?? error);
});
