import { DropdownMenu } from 'radix-ui';
import { BarInsert, CommandDropdown, MenuPictures } from '@canvas/design';
import { pictured, type Command } from './commands';
import { iconOf } from './icons';

/** What can go on a slide, with the keys that add it; shapes are a grid of what they look like. */
export function InsertMenu({ commands, disabled }: { commands: Command[]; disabled: boolean }) {
  const isShape = (c: Command) => c.id.startsWith('insert.shape.');
  const shapes = commands.filter(isShape).map((c) => ({ ...c, icon: iconOf(c.id, 20) }));
  return (
    <CommandDropdown
      disabled={disabled}
      groups={[commands.filter((c) => !isShape(c)).map(pictured)]}
      after={(choose) => (
        <>
          <DropdownMenu.Separator className="dc-menu-separator" />
          <MenuPictures label="Shapes" commands={shapes} choose={choose} />
        </>
      )}
      trigger={<BarInsert disabled={disabled} />}
    />
  );
}
