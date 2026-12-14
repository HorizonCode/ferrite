<dialog id="search-dialog" class="search-dialog" aria-label="Search the docs">
  <div class="search-field">
    <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"
      ><circle cx="11" cy="11" r="7" /><path d="m20.5 20.5-4.2-4.2" /></svg
    >
    <input
      id="search-input"
      type="text"
      placeholder="Search the docs"
      autocomplete="off"
      spellcheck="false"
      aria-controls="search-results"
      aria-describedby="search-status"
      aria-label="Search the docs"
    />
    <button id="search-close" class="search-close" type="button" aria-label="Close search">Esc</button>
  </div>
  <p id="search-status" class="search-status" aria-live="polite"></p>
  <div id="search-results" class="search-results"></div>
  <p class="search-foot">Enter opens the first match. Up and Down move through the list.</p>
</dialog>
