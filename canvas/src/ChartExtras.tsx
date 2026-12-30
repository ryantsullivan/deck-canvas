import { PropertyRow } from '@canvas/design';
import { textOfCell, valueOf, type Growth } from './datagrid';
import type { Element } from './deck';
import { Choice, Typing, Words } from './Fields';

const NO_SORT = ['line', 'area', 'waterfall', 'scatter', 'bubble'];
const NO_TARGET = ['pie', 'doughnut', 'waterfall', 'funnel', 'scatter', 'bubble'];
const NO_GROWTH = [...NO_TARGET, 'percentColumn', 'percentBar'];

interface Target {
  value: number;
  label?: string;
}

const listOf = <T,>(value: unknown): T[] => (Array.isArray(value) ? (value as T[]) : []);

/**
 * What a chart says on top of its data: its order, a target line and a growth arrow. A chart can
 * hold more lines and arrows than one; these fields change the first and leave the others.
 */
export function ChartExtras({
  chart,
  names,
  onChange,
}: {
  chart: Element;
  /** The categories, as far as the page knows them. */
  names: string[];
  onChange: (fields: Record<string, unknown>) => void;
}) {
  const kind = String(chart.chart);
  const [target, ...targets] = listOf<Target>(chart.targets);
  const [arrow, ...arrows] = listOf<Growth>(chart.growth);
  const setTarget = (next: Target | undefined) => {
    const all = next ? [next, ...targets] : targets;
    onChange({ targets: all.length > 0 ? all : undefined });
  };
  const setArrow = (next: Growth | undefined) => {
    const all = next ? [next, ...arrows] : arrows;
    onChange({ growth: all.length > 0 ? all : undefined });
  };
  const places = [...new Set(names)].filter((n) => n !== '');
  const typed = (text: string) => valueOf(chart, { row: 1, column: 1 }, text);
  return (
    <>
      {/* What a chart of this kind cannot show stays reachable while it is set, to take it off. */}
      {(!NO_SORT.includes(kind) || chart.sort !== undefined) && (
        <Choice
          label="Sort"
          value={textOfCell(chart.sort)}
          options={[
            ['', 'As typed'],
            ['descending', 'Largest first'],
            ['ascending', 'Smallest first'],
          ]}
          onChange={(sort) => onChange({ sort: sort || undefined })}
        />
      )}
      {(kind === 'combo' || chart.secondScale !== undefined) && (
        <Choice
          label="Line scale"
          value={chart.secondScale === undefined ? '' : String(chart.secondScale)}
          options={[
            ['', 'As it fits'],
            ['true', 'Its own'],
            ['false', 'The same as the columns'],
          ]}
          onChange={(own) => onChange({ secondScale: own ? own === 'true' : undefined })}
        />
      )}
      {((kind === 'combo' && chart.secondScale !== false) || chart.lineUnits !== undefined) && (
        <Words
          key={`line units ${textOfCell(chart.lineUnits)}`}
          label="Line units"
          short
          hint="%, $ or days"
          value={textOfCell(chart.lineUnits)}
          onChange={(text) => onChange({ lineUnits: text.trim() || undefined })}
        />
      )}
      {(!NO_TARGET.includes(kind) || target) && (
        <PropertyRow label="Target">
          <Typing key={textOfCell(target?.value)} value={textOfCell(target?.value)}>
            <input
              className="dc-field"
              aria-label="Target"
              inputMode="decimal"
              placeholder="None"
              defaultValue={textOfCell(target?.value)}
              onBlur={(e) => {
                const value = typed(e.target.value);
                if (value === (target?.value ?? null)) return;
                if (value === null) setTarget(undefined);
                else if (typeof value === 'number') setTarget({ ...target, value });
                // Words are not a place on the axis.
                else e.target.value = textOfCell(target?.value);
              }}
              onKeyDown={(e) => {
                if (e.key === 'Escape') e.currentTarget.value = textOfCell(target?.value);
                if (e.key === 'Enter') e.currentTarget.blur();
              }}
            />
          </Typing>
        </PropertyRow>
      )}
      {target && (
        <Words
          key={`target ${target.label ?? ''}`}
          label="Target name"
          hint="Target"
          value={target.label ?? ''}
          onChange={(text) => {
            const { label: _, ...rest } = target;
            setTarget(text.trim() ? { ...rest, label: text.trim() } : rest);
          }}
        />
      )}
      {(arrow || (!NO_GROWTH.includes(kind) && places.length > 1)) && (
        <Choice
          label="Growth"
          value={arrow ? `= ${arrow.from}` : '= '}
          options={[['= ', 'No arrow'], ...places.map((n): [string, string] => [`= ${n}`, n])]}
          onChange={(v) => {
            const from = v.slice(2);
            if (!from) return setArrow(undefined);
            // To the last category at first, which is what most arrows are for.
            const last = places.findLast((n) => n !== from) ?? from;
            const to = arrow && arrow.to !== from ? arrow.to : last;
            setArrow({ ...arrow, from, to });
          }}
        />
      )}
      {arrow && (
        <Choice
          label="Until"
          value={`= ${arrow.to}`}
          options={places
            .filter((n) => n !== arrow.from)
            .map((n): [string, string] => [`= ${n}`, n])}
          onChange={(v) => setArrow({ ...arrow, to: v.slice(2) })}
        />
      )}
    </>
  );
}
