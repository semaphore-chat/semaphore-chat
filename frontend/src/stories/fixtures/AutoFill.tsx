/**
 * Fills a form once it is on the page and, if asked, presses its button — as a person would. A
 * story shows the screen's answer (an alert, a rule message), not the typing that led to it.
 */
import { useEffect } from 'react';

export interface AutoFillProps {
  /** Inputs by their `name`, in the order they are filled. */
  fields: Record<string, string>;
  /** The text of the button to press last; without it the fields are only filled and blurred. */
  submit?: string;
  /** Leave each field after filling it, so its blur rule runs. */
  blur?: boolean;
}

export function AutoFill({ fields, submit, blur = false }: AutoFillProps): null {
  useEffect(() => {
    let cancelled = false;
    const started = Date.now();
    const attempt = () => {
      if (cancelled) return;
      const inputs = Object.keys(fields).map((name) =>
        document.querySelector<HTMLInputElement>(`input[name="${name}"]`),
      );
      if (inputs.every(Boolean)) {
        const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set;
        for (const [index, value] of Object.values(fields).entries()) {
          const input = inputs[index]!;
          setter?.call(input, value);
          input.dispatchEvent(new Event('input', { bubbles: true }));
        }
        if (blur) {
          // After React has applied the values, so each blur handler reads what was typed. Focusing
          // first makes each field's own blur run, not only the one that was last typed in.
          window.setTimeout(() => {
            for (const input of inputs) {
              input!.focus();
              input!.blur();
            }
          }, 200);
        }
        if (submit) {
          window.setTimeout(() => {
            const button = Array.from(document.querySelectorAll('button')).find(
              (candidate) => candidate.textContent?.trim() === submit,
            );
            button?.click();
          }, 250);
        }
        return;
      }
      if (Date.now() - started < 4000) window.setTimeout(attempt, 100);
    };
    attempt();
    return () => {
      cancelled = true;
    };
  }, [fields, submit, blur]);
  return null;
}
