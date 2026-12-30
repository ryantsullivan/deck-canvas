// The knobs Claude made for the deck. Moving one writes every value it binds at once, so the slides
// change under the person's hand.
import { useId, useRef } from 'react';
import { IconButton } from '@canvas/design';
import { X } from '@canvas/design/icons';
import type { Tweak } from './model';

/** A step that lands on round numbers, for a slider that names none. */
function stepOf(min: number, max: number, whole: boolean): number {
  const range = max - min;
  return whole || range >= 20 ? 1 : range >= 2 ? 0.1 : 0.01;
}

function Knob({
  tweak,
  where,
  onMove,
  onRemove,
}: {
  tweak: Tweak;
  where: string;
  onMove: (value: number | boolean | string, held?: string) => void;
  onRemove: () => void;
}) {
  const { control, value, label } = tweak;
  const id = useId();
  // One drag of a slider is one step of undo, however long it takes.
  const drag = useRef<string | undefined>(undefined);
  const release = () => (drag.current = undefined);
  const unset = value === null;
  /** A value the control seems to show already is not a change to the browser, so say it here. */
  const settle = (input: HTMLInputElement) => {
    if (unset) onMove(Number(input.value), drag.current);
  };
  const unit = control.kind === 'slider' && control.unit ? ` ${control.unit}` : '';
  return (
    <li className="dk-knob">
      <div className="dk-knob-head">
        <label htmlFor={id}>{label}</label>
        {control.kind === 'slider' && (
          <output htmlFor={id}>{unset ? 'Not set' : `${String(value)}${unit}`}</output>
        )}
        {control.kind === 'toggle' && (
          <input
            id={id}
            type="checkbox"
            role="switch"
            className="dc-switch"
            ref={(input) => {
              if (input) input.indeterminate = unset;
            }}
            checked={value === true}
            onChange={(e) => onMove(e.target.checked)}
          />
        )}
        <IconButton label={`Remove ${label}`} size="sm" onClick={onRemove}>
          <X size={12} aria-hidden="true" />
        </IconButton>
      </div>
      {control.kind === 'slider' && (
        <input
          id={id}
          type="range"
          className="dc-range"
          min={control.min}
          max={control.max}
          step={control.step ?? stepOf(control.min, control.max, tweak.whole)}
          value={unset ? control.min : Number(value)}
          aria-valuetext={unset ? 'Not set' : `${String(value)}${unit}`}
          onPointerDown={(e) => {
            if (e.button === 0) drag.current = crypto.randomUUID();
          }}
          onPointerUp={(e) => {
            if (e.button === 0) settle(e.currentTarget);
            release();
          }}
          onPointerCancel={release}
          onLostPointerCapture={release}
          onBlur={release}
          onKeyDown={release}
          onKeyUp={(e) => {
            if (e.key === 'Home' || e.key.startsWith('Arrow')) settle(e.currentTarget);
          }}
          onChange={(e) => onMove(Number(e.target.value), drag.current)}
        />
      )}
      {control.kind === 'choice' && (
        <select
          id={id}
          className="dc-field"
          value={unset ? '' : String(value)}
          onChange={(e) => onMove(e.target.value)}
        >
          {unset && (
            <option value="" disabled>
              Not set
            </option>
          )}
          {control.options.map((option) => (
            <option key={option}>{option}</option>
          ))}
        </select>
      )}
      <p className="dk-knob-where">{where}</p>
    </li>
  );
}

export function Tweaks({
  tweaks,
  slides,
  editable,
  onMove,
  onRemove,
}: {
  tweaks: Tweak[];
  /** The deck's slides in order, by id. */
  slides: string[];
  editable: boolean;
  onMove: (id: string, value: number | boolean | string, held?: string) => void;
  onRemove: (id: string) => void;
}) {
  const heading = useId();
  const where = (reach: string[]) => {
    if (reach.length === 0) return 'Changes nothing on the slides now';
    if (reach.length === slides.length) return 'On every slide';
    if (reach.length === 1) return `On slide ${slides.indexOf(reach[0]!) + 1}`;
    return `On ${reach.length} slides`;
  };
  return (
    <section className="dk-tweaks" aria-labelledby={heading}>
      <h2 id={heading}>Tweaks</h2>
      <fieldset disabled={!editable}>
        <ul>
          {tweaks.map((t) => (
            <Knob
              key={t.id}
              tweak={t}
              where={where(t.reach)}
              onMove={(value, held) => onMove(t.id, value, held)}
              onRemove={() => onRemove(t.id)}
            />
          ))}
        </ul>
      </fieldset>
    </section>
  );
}
