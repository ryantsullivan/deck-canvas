import { useState } from 'react';
import {
  AlignCenterHorizontal,
  AlignEndHorizontal,
  AlignStartHorizontal,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignStart,
} from '@canvas/design/icons';
import { Button, Checkbox, ColorField, PropertyGroup, PropertyRow } from '@canvas/design';
import type { Command } from './commands';
import { ChartKind } from './ChartKinds';
import { asKind, asksMore, csvOf, rowsIn, textOfCell } from './datagrid';
import type { Element } from './deck';
import type { Box } from './edit';
import { ChartExtras } from './ChartExtras';
import { Choice, Radios, Words } from './Fields';
import { useUnsaved } from './pause';
import { AS_LAYOUT, paints, sizes } from './paints';
import { isFlowing } from './edit';
import { SHAPES } from './insert';
import { SIDES, type Side } from './lines';
import type { Look, ThemeTokens, Zone } from './model';
import {
  aims,
  called,
  changed,
  drawnColor,
  has,
  leaves,
  shared,
  styled,
  withFields,
  withStyle,
  type Property,
} from './properties';

/** A length in inches, taken on Enter or when the person leaves it; the arrows step an eighth. */
function Inches({
  label,
  value,
  readOnly,
  onChange,
}: {
  label: string;
  value: number;
  readOnly?: boolean;
  /** `stepped` for one of the arrows, which come in quick succession. */
  onChange: (value: number, stepped?: boolean) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  useUnsaved(draft !== null);
  const shown = String(Math.round(value * 100) / 100);
  const read = (text: string) => {
    const n = Number(text.replace(',', '.'));
    return text.trim() && Number.isFinite(n) ? n : null;
  };
  const take = (text: string) => {
    setDraft(null);
    const n = read(text);
    if (n !== null && text !== shown) onChange(n);
  };
  return (
    <label className="dk-inches">
      <span aria-hidden="true">{label.charAt(0)}</span>
      <input
        className="dc-field"
        inputMode="decimal"
        aria-label={`${label}, in inches`}
        readOnly={readOnly}
        value={draft ?? shown}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={(e) => draft !== null && take(e.target.value)}
        onKeyDown={(e) => {
          const step = { ArrowUp: 0.125, ArrowDown: -0.125 }[e.key];
          if (readOnly) return;
          if (step) {
            e.preventDefault();
            setDraft(null);
            onChange(((draft === null ? null : read(draft)) ?? value) + step, true);
          } else if (e.key === 'Enter') take(e.currentTarget.value);
          else if (e.key === 'Escape') setDraft(null);
        }}
      />
      <span aria-hidden="true">in</span>
    </label>
  );
}

/** What a chart draws and says around its data. */
function ChartFields({
  chart,
  onChange,
  onData,
}: {
  chart: Element;
  onData?: () => void;
  onChange: (fields: Record<string, unknown>) => void;
}) {
  const highlight = Array.isArray(chart.highlight) ? (chart.highlight as string[]) : [];
  const names =
    csvOf(chart) === undefined
      ? rowsIn(chart)
          .slice(1)
          .map((r) => textOfCell(r[0]))
      : highlight;
  const words = (field: string, label: string, hint: string, short = false) => (
    <Words
      key={`${field} ${String(chart[field] ?? '')}`}
      label={label}
      hint={hint}
      short={short}
      value={String(chart[field] ?? '')}
      onChange={(text) => onChange({ [field]: text.trim() || undefined })}
    />
  );
  return (
    <>
      <ChartKind
        value={String(chart.chart)}
        onChange={(kind) => {
          const fields = asKind(chart, kind);
          onChange(fields);
          // New columns are for the person to fill in.
          if (asksMore(chart, kind)) onData?.();
        }}
      />
      {chart.chart !== 'area' && names.length > 0 && (
        <Choice
          label="Pick out"
          value={highlight.length > 1 ? 'mixed' : `= ${highlight[0] ?? ''}`}
          options={[
            ['= ', 'Nothing'],
            ...[...new Set(names)]
              .filter((n) => n !== '')
              .map((n): [string, string] => [`= ${n}`, n]),
          ]}
          onChange={(v) => onChange({ highlight: v === '= ' ? undefined : [v.slice(2)] })}
        />
      )}
      <Checkbox
        checked={chart.labels === true}
        onChange={(on) => onChange({ labels: on || undefined })}
      >
        {['scatter', 'bubble'].includes(String(chart.chart))
          ? 'Name the points'
          : 'Show the values'}
      </Checkbox>
      <ChartExtras chart={chart} names={names} onChange={onChange} />
      {words('exhibit', 'Title', 'What it shows, and when')}
      {words('units', 'Units', 'Hours, $m or %', true)}
      {words('source', 'Source', 'Where the numbers come from')}
    </>
  );
}

/** How the selected elements look, in the brand pack's own fonts, sizes and colours. */
export function Properties({
  elements,
  typing,
  looks,
  zones,
  theme,
  place,
  tall,
  shaped = false,
  ends,
  editable,
  onChange,
  onPlace,
  onDone,
  onData,
  fill,
}: {
  elements: Element[];
  /** Whether the words of the one that is selected are being typed. */
  typing: boolean;
  /** How the text of each element is set where it is drawn. */
  looks: Record<string, Look>;
  /** The zones of the slide's layout. */
  zones: Zone[];
  theme: ThemeTokens;
  /** Where the one selected element is. */
  place?: Box;
  /** How tall a table is drawn, whatever its place. */
  tall?: number;
  /** Its width and height go together, as a picture's do. */
  shaped?: boolean;
  /** What the ends of the one selected line follow. */
  ends?: {
    at: (side: Side) => string | undefined;
    options: (side: Side) => [string, string][];
    onChange: (side: Side, id: string | undefined) => void;
  };
  editable: boolean;
  onChange: (elements: Element[]) => void;
  /** The element's new place; changes with one `tag` in quick succession undo together. */
  onPlace: (box: Box, tag?: string) => void;
  /** The person pressed Escape, to go back to the slide. */
  onDone: () => void;
  /** Show the cells of the one selected chart or table. */
  onData?: () => void;
  /** What an empty box of the layout can hold besides words. */
  fill: Command[];
}) {
  const all = leaves(elements);
  const any = (property: Property) => aims(elements, property).length > 0;
  const only = elements.length === 1 ? elements[0]! : undefined;
  const look = (property: Property) => shared(elements, property, zones, looks);
  const each = (change: (e: Element) => Element) =>
    onChange(elements.map((e) => changed(e, change)));
  /** Set a property; `layout` leaves it to the layout. */
  const set = (property: string) => (value: string) =>
    onChange(elements.map((e) => withStyle(e, property, value === 'layout' ? undefined : value)));
  const setField = (field: string) => (value: unknown) => each((e) => ({ ...e, [field]: value }));

  const none = [{ value: 'none', name: 'None' }];
  const asLayout = [{ value: 'layout', name: AS_LAYOUT }];
  /** What stands in rows and columns has a look of the house style, where it has none of its own. */
  const byLayout = (property: Property) => aims(elements, property).some(isFlowing);
  const lines = all.every((e) => e.type === 'connector');
  const sides: [keyof Box, string][] = [
    ['x', 'X'],
    ['y', 'Y'],
    ['w', 'Width'],
    ['h', 'Height'],
  ];

  // What the layout and the text's own size come to, while nothing is set.
  const same = <T,>(property: Property, of: (e: Element) => T | undefined): T | undefined => {
    const drawn = aims(elements, property).map(of);
    return drawn.every((value) => value === drawn[0]) ? drawn[0] : undefined;
  };
  const size = look('size') === undefined ? same('size', (e) => looks[e.id]?.size) : undefined;
  const font = look('font') === undefined ? same('font', (e) => looks[e.id]?.font) : undefined;
  const points = size && Math.round(size);
  const color = (
    <PropertyRow label="Color">
      <ColorField
        label="Color"
        value={look('color') ?? 'layout'}
        now={same('color', (e) => drawnColor(e, looks, theme))}
        disabled={!editable}
        options={paints(theme, look('color'), asLayout)}
        onChange={set('color')}
      />
    </PropertyRow>
  );
  const aligned = (
    <PropertyRow label="Align">
      <div className="dk-aligns">
        <Radios
          bare
          label="Across"
          className="dk-segments"
          value={look('align')}
          options={[
            { value: 'left', name: 'Left', look: <TextAlignStart size={14} /> },
            { value: 'center', name: 'Center', look: <TextAlignCenter size={14} /> },
            { value: 'right', name: 'Right', look: <TextAlignEnd size={14} /> },
          ]}
          onChange={set('align')}
        />
        <Radios
          bare
          label="Up and down"
          className="dk-segments"
          value={look('anchor')}
          options={[
            { value: 'top', name: 'Top', look: <AlignStartHorizontal size={14} /> },
            { value: 'middle', name: 'Middle', look: <AlignCenterHorizontal size={14} /> },
            { value: 'bottom', name: 'Bottom', look: <AlignEndHorizontal size={14} /> },
          ]}
          onChange={set('anchor')}
        />
      </div>
    </PropertyRow>
  );

  return (
    <section
      className="dk-properties"
      aria-label="Properties"
      onKeyDown={(e) => {
        // A list of colours closes with it first.
        if (e.key !== 'Escape' || e.defaultPrevented) return;
        // Told to the panel around it too, so that it does not take the key as its own.
        e.preventDefault();
        onDone();
      }}
    >
      <h2>{called(elements, typing)}</h2>
      <fieldset disabled={!editable}>
        {fill.length > 0 && (
          <div className="dk-fill" role="group" aria-label="Put in this box">
            {fill.map((c) => (
              <Button key={c.id} size="sm" disabled={!c.enabled} onClick={c.run}>
                {c.icon}
                {c.title}
              </Button>
            ))}
          </div>
        )}
        {onData && (
          <Button size="sm" onClick={onData}>
            {only?.type === 'table' ? 'Edit cells' : 'Edit data'}
          </Button>
        )}
        {all.length > 0 && all.every((e) => e.type === 'shape') && (
          <Choice
            label="Shape"
            value={all.every((e) => e.shape === all[0]!.shape) ? String(all[0]!.shape) : 'mixed'}
            options={SHAPES.map((s) => [s.shape, s.title])}
            onChange={setField('shape')}
          />
        )}
        {only?.type === 'chart' && (
          <ChartFields
            key={only.id}
            chart={only}
            onChange={(fields) => each((e) => withFields(e, fields))}
            onData={onData}
          />
        )}
        {all.length > 0 && all.every((e) => e.type === 'image') && (
          <Choice
            label="Fit"
            value={sameOf(all, (e) => e.fit ?? 'contain')}
            options={[
              ['contain', 'The whole picture'],
              ['cover', 'Fill the box'],
            ]}
            onChange={setField('fit')}
          />
        )}
        {only?.type === 'image' && (
          <Words
            label="What it shows"
            hint="Say it for people who cannot see the picture"
            key={`alt ${only.id} ${String(only.alt ?? '')}`}
            value={String(only.alt ?? '')}
            onChange={setField('alt')}
          />
        )}
        {only?.type === 'table' && (
          <Checkbox checked={only.header !== false} onChange={(on) => setField('header')(on)}>
            The first row is a heading
          </Checkbox>
        )}
        {lines && all.length > 0 && (
          <>
            {ends &&
              SIDES.map((side) => (
                <Choice
                  key={side}
                  label={side === 'from' ? 'From' : 'To'}
                  value={ends.at(side) ?? ''}
                  options={[['', 'A place of its own'], ...ends.options(side)]}
                  onChange={(id) => ends.onChange(side, id || undefined)}
                />
              ))}
            <Choice
              label="Arrow"
              value={sameOf(all, (e) => e.arrow ?? 'end')}
              options={[
                ['end', 'At the end'],
                ['start', 'At the start'],
                ['both', 'At both ends'],
                ['none', 'None'],
              ]}
              onChange={setField('arrow')}
            />
            <Choice
              label="Path"
              value={sameOf(
                all,
                (e) => (e.style as { route?: string } | undefined)?.route ?? 'layout',
              )}
              options={[
                ['layout', 'What fits'],
                ['straight', 'Straight'],
                ['elbow', 'With corners'],
              ]}
              onChange={set('route')}
            />
          </>
        )}
        {(any('fill') || any('line')) && (
          <PropertyGroup label={any('fill') ? 'Fill and line' : 'Look'}>
            {any('fill') && (
              <PropertyRow label="Fill">
                <ColorField
                  label="Fill"
                  value={look('fill') ?? 'layout'}
                  now={same('fill', (e) => looks[e.id]?.fill)}
                  disabled={!editable}
                  options={paints(
                    theme,
                    look('fill'),
                    byLayout('fill') ? [...asLayout, ...none] : none,
                  )}
                  onChange={set('fill')}
                />
              </PropertyRow>
            )}
            {any('line') && (
              <PropertyRow label={any('fill') ? 'Line' : 'Color'}>
                <ColorField
                  label={any('fill') ? 'Line' : 'Color'}
                  value={look('line') ?? 'layout'}
                  disabled={!editable}
                  options={paints(
                    theme,
                    look('line'),
                    byLayout('line') ? [...asLayout, ...none] : lines ? [] : none,
                  )}
                  onChange={set('line')}
                />
              </PropertyRow>
            )}
            {any('line') && (lines || !['', 'none'].includes(look('line') ?? '')) && (
              <Choice
                label="Thickness"
                value={sameOf(
                  all,
                  (e) => (e.style as { weight?: string } | undefined)?.weight ?? 'thin',
                )}
                options={[
                  ['thin', 'Thin'],
                  ['medium', 'Medium'],
                  ['thick', 'Thick'],
                ]}
                onChange={set('weight')}
              />
            )}
            {lines && (
              <Choice
                label="Dash"
                value={sameOf(
                  all,
                  (e) => (e.style as { dash?: string } | undefined)?.dash ?? 'solid',
                )}
                options={[
                  ['solid', 'Solid'],
                  ['dash', 'Dashed'],
                ]}
                onChange={set('dash')}
              />
            )}
          </PropertyGroup>
        )}
        {any('color') && !any('font') && color}
        {any('font') && (
          <PropertyGroup label="Text" bare={called(elements, typing) === 'Text'}>
            <Choice
              label="Font"
              value={look('font') ?? 'layout'}
              options={[
                ['layout', font ? `${AS_LAYOUT}, ${font}` : AS_LAYOUT],
                ['heading', 'Heading'],
                ['body', 'Body'],
              ]}
              onChange={set('font')}
            />
            <Choice
              label="Size"
              value={look('size') ?? 'layout'}
              options={[
                ['layout', points === undefined ? AS_LAYOUT : `${AS_LAYOUT}, ${points}`],
                ...sizes(theme),
              ]}
              onChange={set('size')}
            />
            {any('color') && color}
            {any('align') && aligned}
          </PropertyGroup>
        )}
        {any('align') && !any('font') && aligned}
        {place && only?.type !== 'connector' && (
          <PropertyGroup label="Position and size">
            <div key={`place ${elements.map((e) => e.id).join(' ')}`} className="dk-place">
              {sides.map(([side, label]) => (
                <Inches
                  key={side}
                  label={label}
                  value={side === 'h' && tall !== undefined ? tall : place[side]}
                  // A table is as tall as its rows.
                  readOnly={side === 'h' && tall !== undefined}
                  onChange={(n, stepped) => {
                    const least = side === 'w' || side === 'h' ? Math.max(0.25, n) : n;
                    const next = { ...place, [side]: least };
                    if (shaped && side === 'w') next.h = (least * place.h) / place.w;
                    if (shaped && side === 'h') next.w = (least * place.w) / place.h;
                    onPlace(next, stepped ? `step ${side}` : undefined);
                  }}
                />
              ))}
            </div>
          </PropertyGroup>
        )}
      </fieldset>
    </section>
  );
}

/** The value every element gives, or `mixed`. */
function sameOf(elements: Element[], value: (e: Element) => unknown): string {
  const all = new Set(elements.map((e) => String(value(e))));
  return all.size === 1 ? [...all][0]! : 'mixed';
}
