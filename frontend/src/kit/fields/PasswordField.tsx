import { useEffect, useId, useRef, useState, type JSX } from 'react';
import { IconButton } from '../controls/IconButton';
import { TextField } from './TextField';

export interface PasswordFieldProps {
  /** Names the field; shown above it. */
  label: string;
  value: string;
  onChange: (value: string) => void;
  /** Which password the browser may offer to fill: the one being entered, or a new one being chosen. */
  autoComplete: 'current-password' | 'new-password';
  name: string;
  /** An error message. Marks the field invalid and replaces the helper. */
  error?: string;
  helper?: string;
  required?: boolean;
  disabled?: boolean;
  id?: string;
}

/**
 * A password input in the Lounge look: a TextField with a reveal toggle at its end. The toggle is
 * a pressed button (`Show password` / `Hide password`) that switches the input between password and
 * text and names the input it controls. A form submit hides the password again, so a revealed one
 * is never left on screen after signing in.
 */
export function PasswordField({
  label,
  value,
  onChange,
  autoComplete,
  name,
  error,
  helper,
  required = false,
  disabled = false,
  id,
}: PasswordFieldProps): JSX.Element {
  const uid = useId();
  const inputId = id ?? `${uid}-input`;
  const [visible, setVisible] = useState(false);
  const inputRef = useRef<HTMLInputElement | HTMLTextAreaElement>(null);

  // Hide on submit, wherever the form is submitted from. The effect runs once: a field keeps its
  // input's form for its lifetime.
  useEffect(() => {
    const form = inputRef.current?.form;
    if (!form) return undefined;
    const hide = () => setVisible(false);
    form.addEventListener('submit', hide);
    return () => form.removeEventListener('submit', hide);
  }, []);

  return (
    <TextField
      label={label}
      value={value}
      onChange={onChange}
      type={visible ? 'text' : 'password'}
      autoComplete={autoComplete}
      name={name}
      error={error}
      helper={helper}
      required={required}
      disabled={disabled}
      id={inputId}
      ref={inputRef}
      endAdornment={
        <IconButton
          icon={visible ? 'EyeOff' : 'Eye'}
          label="Show password"
          size="sm"
          selected={visible}
          disabled={disabled}
          aria-controls={inputId}
          onClick={() => setVisible((shown) => !shown)}
          // Safari and Firefox on macOS do not focus a clicked <button>: without this, focus leaves
          // the input, PasswordBlurGuard sees no relatedTarget and checks the field mid-edit. Keeping
          // focus in the input also lets the user carry on typing with the password revealed.
          onMouseDown={(event) => event.preventDefault()}
        />
      }
    />
  );
}
