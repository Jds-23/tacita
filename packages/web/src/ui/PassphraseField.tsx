import { useId, useState } from "react";
import { EyeIcon, EyeOffIcon } from "./icons";

interface PassphraseFieldProps {
  readonly value: string;
  readonly onChange: (passphrase: string) => void;
  readonly isNew?: boolean;
  readonly autoFocus?: boolean;
}

export function PassphraseField({ value, onChange, isNew = false, autoFocus = false }: PassphraseFieldProps) {
  const id = useId();
  const [isVisible, setIsVisible] = useState(false);
  const action = isVisible ? "Hide characters" : "Show characters";
  return (
    <div className="passphrase">
      <label htmlFor={id}>Password</label>
      <div className="passphrase-input">
        <input
          id={id}
          type={isVisible ? "text" : "password"}
          autoComplete={isNew ? "new-password" : "current-password"}
          autoCapitalize="none"
          spellCheck={false}
          autoFocus={autoFocus}
          value={value}
          onChange={({ target }) => onChange(target.value)}
        />
        <button type="button" aria-label={action} title={action} onClick={() => setIsVisible(!isVisible)}>
          {isVisible ? <EyeOffIcon /> : <EyeIcon />}
        </button>
      </div>
    </div>
  );
}
