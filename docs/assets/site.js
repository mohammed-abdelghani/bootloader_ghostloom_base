/* GhostLoom landing — progressive enhancement only.
   All content is readable with JavaScript disabled. */
(function () {
  "use strict";

  document.documentElement.classList.add("js");

  /* Theme: ?theme= param wins, then explicit choice, else follow the OS. */
  var root = document.documentElement;
  var param = null;
  try { param = new URLSearchParams(location.search).get("theme"); } catch (e) { /* ignore */ }
  if (param === "light" || param === "dark") {
    root.setAttribute("data-theme", param);
    try { localStorage.setItem("gl-theme", param); } catch (e) { /* ignore */ }
  } else {
    var stored = null;
    try { stored = localStorage.getItem("gl-theme"); } catch (e) { /* private mode */ }
    if (stored === "light" || stored === "dark") {
      root.setAttribute("data-theme", stored);
    }
  }

  document.querySelectorAll("[data-theme-toggle]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var cur = root.getAttribute("data-theme");
      var dark = cur
        ? cur === "dark"
        : window.matchMedia("(prefers-color-scheme: dark)").matches;
      var next = dark ? "light" : "dark";
      root.setAttribute("data-theme", next);
      try { localStorage.setItem("gl-theme", next); } catch (e) { /* ignore */ }
      syncThemeIcons();
    });
  });

  function syncThemeIcons() {
    var dark = root.getAttribute("data-theme") === "dark" ||
      (!root.getAttribute("data-theme") &&
        window.matchMedia("(prefers-color-scheme: dark)").matches);
    document.querySelectorAll("[data-theme-icon]").forEach(function (el) {
      el.textContent = dark ? "☀︎" : "☾";
      el.setAttribute("aria-label", dark ? "Switch to light mode" : "Switch to dark mode");
    });
  }
  syncThemeIcons();

  /* Mobile nav. */
  var burger = document.querySelector("[data-nav-toggle]");
  var navLinks = document.querySelector("[data-nav-links]");
  if (burger && navLinks) {
    burger.addEventListener("click", function () {
      var open = navLinks.classList.toggle("open");
      burger.setAttribute("aria-expanded", open ? "true" : "false");
    });
    navLinks.querySelectorAll("a").forEach(function (a) {
      a.addEventListener("click", function () {
        navLinks.classList.remove("open");
        burger.setAttribute("aria-expanded", "false");
      });
    });
  }

  /* Scroll reveal. */
  var revealEls = document.querySelectorAll(".reveal");
  if ("IntersectionObserver" in window &&
      !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          entry.target.classList.add("in");
          io.unobserve(entry.target);
        }
      });
    }, { threshold: 0.12, rootMargin: "0px 0px -40px 0px" });
    revealEls.forEach(function (el) { io.observe(el); });
  } else {
    revealEls.forEach(function (el) { el.classList.add("in"); });
  }

  /* Terminal copy button. */
  document.querySelectorAll("[data-copy]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var target = document.querySelector(btn.getAttribute("data-copy"));
      if (!target) return;
      var text = target.textContent;
      function done() {
        btn.classList.add("copied");
        var label = btn.getAttribute("data-copy-label") || "Copy";
        var old = btn.textContent;
        btn.textContent = btn.getAttribute("data-copied-label") || "Copied";
        setTimeout(function () {
          btn.classList.remove("copied");
          btn.textContent = old || label;
        }, 1600);
      }
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(done, function () { fallback(); });
      } else {
        fallback();
      }
      function fallback() {
        var ta = document.createElement("textarea");
        ta.value = text;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        try { document.execCommand("copy"); done(); } catch (e) { /* ignore */ }
        document.body.removeChild(ta);
      }
    });
  });
})();
