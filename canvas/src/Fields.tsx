import { useId, useState, type FormEvent, type ReactNode } from 'react';
import { PropertyRow, Select, Tooltip } from '@canvas/design';
import { useUnsaved } from './pause';

/** A row of small choices, one of them pressed; the arrow keys move along it. */
export function Radios({
  label,
  value,
  options,
  onChange,
  className,
  bare,
}: {
  label: string;
  value: string | undefined;
  options: { value: string; name: string; look: ReactNode }[];
  onChange: (value: string) => void;
  className: string;
  /** Without its name in front of it. */
  bare?: boolean;
}) {
  const name = useId();
  const choices = (
    <div role="radiogroup" aria-label={label} className={className}>
      {options.map((o) => (
        <Tooltip key={o.value} content={o.name} side="top">
          {/* The name is for the pointer; opened by the keys it would take the first Escape. */}
          <label onFocus={(e) => e.preventDefault()}>
            <input
              type="radio"
              name={name}
              aria-label={o.name}
              checked={value === o.value}
              onChange={() => onChange(o.value)}
            />
            {o.look}
          </label>
        </Tooltip>
      ))}
    </div>
  );
  return bare ? choices : <PropertyRow label={label}>{choices}</PropertyRow>;
}

/** A list of values, with the shared one chosen, or none while they differ. */
export function Choice({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
}) {
  return (
    <PropertyRow label={label}>
      <Select label={label} value={value} options={options} onChange={onChange} />
    </PropertyRow>
  );
}

/** Around a field that is saved when the person leaves it. Until then the page says that it is saving. */
export function Typing({ value, children }: { value: string; children: ReactNode }) {
  const [holds, setHolds] = useState(false);
  useUnsaved(holds);
  return (
    <div
      className="dk-held"
      onInput={(e: FormEvent) => setHolds((e.target as HTMLInputElement).value !== value)}
      onBlur={() => setHolds(false)}
    >
      {children}
    </div>
  );
}

/**
 * A few words, taken on Enter or when the person leaves them. Give each value a key of its own.
 * `short` is for a word or two, which stand beside their label.
 */
export function Words({
  label,
  value,
  hint,
  short,
  onChange,
}: {
  label: string;
  value: string;
  hint?: string;
  short?: boolean;
  onChange: (text: string) => void;
}) {
  const [holds, setHolds] = useState(false);
  useUnsaved(holds);
  return (
    <label className={short ? 'dc-property' : 'dk-alt'}>
      <span className="dc-property-label">{label}</span>
      <textarea
        className="dc-field"
        rows={1}
        defaultValue={value}
        placeholder={hint}
        onInput={(e) => setHolds(e.currentTarget.value !== value)}
        onBlur={(e) => {
          setHolds(false);
          if (e.target.value !== value) onChange(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return e.stopPropagation();
          // Escape leaves the words as they were; the blur that follows then has nothing to save.
          if (e.key === 'Escape') e.currentTarget.value = value;
          if (e.key !== 'Enter' || e.shiftKey) return;
          e.preventDefault();
          e.currentTarget.blur();
        }}
      />
    </label>
  );
}
