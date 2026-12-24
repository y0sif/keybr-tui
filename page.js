for (const button of document.querySelectorAll('#install .copy')) {
  const command = button.previousElementSibling;
  const status = button.nextElementSibling;
  let reset;
  button.hidden = false;
  button.addEventListener('click', async () => {
    clearTimeout(reset);
    try {
      await navigator.clipboard.writeText(command.textContent);
      button.textContent = 'Copied';
      status.textContent = 'Command copied';
    } catch {
      window.getSelection().selectAllChildren(command);
      button.textContent = 'Ctrl+C';
      status.textContent = 'Command selected. Copy it manually.';
    }
    reset = setTimeout(() => {
      button.textContent = 'Copy';
      status.textContent = '';
    }, 2000);
  });
}

function revealQuestion() {
  const question = document.getElementById(location.hash.slice(1));
  if (question?.matches('#faq details')) question.open = true;
}
revealQuestion();
window.addEventListener('hashchange', revealQuestion);
