// Picks the language before the first paint: the address, then the last choice, then the browser.
(function () {
  var asked = new URLSearchParams(location.search).get("lang");
  var saved = null;
  try { saved = localStorage.getItem("lang"); } catch (e) {}
  var lang = asked || saved || (navigator.language || "en");
  document.documentElement.lang = lang.slice(0, 2) === "vi" ? "vi" : "en";
  document.documentElement.classList.add("js");
})();
