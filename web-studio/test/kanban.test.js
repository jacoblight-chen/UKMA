// T3.3: the kanban console's pure logic (Track F, design §5.17). Covers the
// state layer (apply/select/arm/confirm) and the asset layer (input builders,
// validators). No DOM, no API ??pure functions only.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  applyKanban,
  armKanbanTransition,
  confirmKanbanTransition,
  createState,
  getSelectedKanbanBoard,
  selectKanbanBoard,
} from '../src/state.js';
import {
  kanbanBoardCreateInput,
  kanbanBoardListInput,
  kanbanCardCreateInput,
  kanbanCardGetInput,
  kanbanCardTransitionInput,
  validateKanbanBoardCreate,
  validateKanbanBoardList,
  validateKanbanCardCreate,
  validateKanbanCardGet,
  validateKanbanCardTransition,
} from '../src/assets.js';

// ---- asset: input builders ----

test('kanbanBoardListInput builds an empty read input', () => {
  assert.deepEqual(kanbanBoardListInput(), {});
});

test('kanbanCardGetInput trims board + card ids', () => {
  assert.deepEqual(kanbanCardGetInput({ board_id: ' b1 ', card_id: ' c1 ' }), {
    board_id: 'b1',
    card_id: 'c1',
  });
});

test('kanbanBoardCreateInput is a write with an idempotency key', () => {
  const { input, idempotencyKey } = kanbanBoardCreateInput({ board_id: 'b1' });
  assert.deepEqual(input, { board_id: 'b1' });
  assert.match(idempotencyKey, /^studio-admin-kanban-board_create-b1$/);
});

test('kanbanCardCreateInput parses a newline goal list and omits empty optionals', () => {
  const { input } = kanbanCardCreateInput({
    board_id: 'b1',
    card_id: 'c1',
    title: 'Do it',
    status: 'open',
    goal: 'a\nb\n\n c\n',
  });
  assert.deepEqual(input, {
    board_id: 'b1',
    card_id: 'c1',
    title: 'Do it',
    status: 'open',
    goal: ['a', 'b', 'c'],
  });
});

test('kanbanCardCreateInput omits status/goal when blank', () => {
  const { input } = kanbanCardCreateInput({
    board_id: 'b1',
    card_id: 'c1',
    title: 'Do it',
  });
  assert.deepEqual(input, { board_id: 'b1', card_id: 'c1', title: 'Do it' });
});

test('kanbanCardTransitionInput includes optional agent_id/note only when set', () => {
  const { input, idempotencyKey } = kanbanCardTransitionInput({
    board_id: 'b1',
    card_id: 'c1',
    transition: 'claim',
    agent_id: 'a1',
    note: 'n',
  });
  assert.deepEqual(input, {
    board_id: 'b1',
    card_id: 'c1',
    transition: 'claim',
    agent_id: 'a1',
    note: 'n',
  });
  assert.match(idempotencyKey, /^studio-admin-kanban-card_transition-c1$/);
  const bare = kanbanCardTransitionInput({
    board_id: 'b1',
    card_id: 'c1',
    transition: 'claim',
  });
  assert.deepEqual(bare.input, { board_id: 'b1', card_id: 'c1', transition: 'claim' });
});

// ---- asset: validators ----

test('validateKanbanBoardList always passes', () => {
  assert.equal(validateKanbanBoardList(), null);
});

test('validateKanbanCardGet requires board + card id', () => {
  assert.equal(validateKanbanCardGet({}), 'a board id is required');
  assert.equal(validateKanbanCardGet({ board_id: 'b1' }), 'a card id is required');
  assert.equal(validateKanbanCardGet({ board_id: 'b1', card_id: 'c1' }), null);
});

test('validateKanbanBoardCreate requires board id', () => {
  assert.equal(validateKanbanBoardCreate({}), 'a board id is required');
  assert.equal(validateKanbanBoardCreate({ board_id: 'b1' }), null);
});

test('validateKanbanCardCreate requires board + card id + title', () => {
  assert.equal(validateKanbanCardCreate({}), 'a board id is required');
  assert.equal(
    validateKanbanCardCreate({ board_id: 'b1' }),
    'a card id is required',
  );
  assert.equal(
    validateKanbanCardCreate({ board_id: 'b1', card_id: 'c1' }),
    'a title is required',
  );
  assert.equal(
    validateKanbanCardCreate({ board_id: 'b1', card_id: 'c1', title: 't' }),
    null,
  );
});

test('validateKanbanCardTransition requires board + card id + verb', () => {
  assert.equal(validateKanbanCardTransition({}), 'a board id is required');
  assert.equal(
    validateKanbanCardTransition({ board_id: 'b1' }),
    'a card id is required',
  );
  assert.equal(
    validateKanbanCardTransition({ board_id: 'b1', card_id: 'c1' }),
    'a transition is required',
  );
  assert.equal(
    validateKanbanCardTransition({ board_id: 'b1', card_id: 'c1', transition: 'claim' }),
    null,
  );
});

// ---- state: apply ----

test('applyKanban board_list stores boards and refreshes the selected board cards', () => {
  const s0 = selectKanbanBoard(createState({ scopes: [] }), 'b1');
  const s1 = applyKanban(
    s0,
    {
      data: {
        boards: [
          { board_id: 'b1', cards: [{ card_id: 'c1', title: 't', status: 'open' }] },
        ],
      },
    },
    'board_list',
  );
  assert.equal(s1.assets.kanban.boards.length, 1);
  assert.equal(s1.assets.kanban.cards.length, 1);
  assert.equal(s1.assets.kanban.cards[0].card_id, 'c1');
  assert.equal(s1.assets.kanbanLastAction.op, 'board_list');
});

test('applyKanban card_get stores the selected card', () => {
  const s0 = applyKanban(createState({ scopes: [] }), { data: {} }, 'board_list');
  const s1 = applyKanban(
    s0,
    { data: { board_id: 'b1', card_id: 'c1', card: { frontmatter: { id: 'c1' } } } },
    'card_get',
  );
  assert.equal(s1.assets.kanban.selectedCard.card_id, 'c1');
  assert.deepEqual(s1.assets.kanban.selectedCard.card.frontmatter, { id: 'c1' });
});

test('applyKanban card_transition refreshes the card status in the board', () => {
  const withCard = applyKanban(
    createState({ scopes: [] }),
    {
      data: {
        boards: [
          { board_id: 'b1', cards: [{ card_id: 'c1', title: 't', status: 'open' }] },
        ],
      },
    },
    'board_list',
  );
  const s1 = applyKanban(
    withCard,
    { data: { board_id: 'b1', card_id: 'c1', status: 'in_progress', owner: 'a1' } },
    'card_transition',
  );
  const board = s1.assets.kanban.boards.find((b) => b.board_id === 'b1');
  assert.equal(board.cards[0].status, 'in_progress');
  assert.equal(board.cards[0].owner, 'a1');
});

test('applyKanban card_get stores the card etag on the selected card', () => {
  const s0 = applyKanban(createState({ scopes: [] }), { data: {} }, 'board_list');
  const s1 = applyKanban(
    s0,
    {
      data: {
        board_id: 'b1',
        card_id: 'c1',
        card: { frontmatter: { id: 'c1' } },
        etag: 'v1',
      },
    },
    'card_get',
  );
  assert.equal(s1.assets.kanban.selectedCard.etag, 'v1');
  // A response without an etag stores null (the transition is then refused
  // by name rather than sent unguarded).
  const s2 = applyKanban(
    s0,
    { data: { board_id: 'b1', card_id: 'c1', card: { frontmatter: { id: 'c1' } } } },
    'card_get',
  );
  assert.equal(s2.assets.kanban.selectedCard.etag, null);
});

test('applyKanban card_transition invalidates the stored etag of the transitioned card', () => {
  const read = applyKanban(
    applyKanban(createState({ scopes: [] }), { data: {} }, 'board_list'),
    {
      data: {
        board_id: 'b1',
        card_id: 'c1',
        card: { frontmatter: { id: 'c1', status: 'open' } },
        etag: 'v1',
      },
    },
    'card_get',
  );
  // The write bumps the card's etag and the response carries no new tag:
  // the stored guard goes stale for the transitioned card.
  const s1 = applyKanban(
    read,
    { data: { board_id: 'b1', card_id: 'c1', status: 'in_progress', owner: 'a1' } },
    'card_transition',
  );
  assert.equal(s1.assets.kanban.selectedCard.etag, null);
  assert.equal(s1.assets.kanban.selectedCard.card.frontmatter.status, 'in_progress');
  // A transition of a different card leaves the stored etag intact.
  const s2 = applyKanban(
    read,
    { data: { board_id: 'b1', card_id: 'c2', status: 'blocked' } },
    'card_transition',
  );
  assert.equal(s2.assets.kanban.selectedCard.etag, 'v1');
});

test('applyKanban records the last action for an unknown op (default case)', () => {
  const s1 = applyKanban(createState({ scopes: [] }), { data: { foo: 1 } }, 'unknown_op');
  assert.equal(s1.assets.kanbanLastAction.op, 'unknown_op');
  assert.deepEqual(s1.assets.kanbanLastAction.data, { foo: 1 });
});

// ---- state: select + board accessor ----

test('selectKanbanBoard sets the selected board and clears the card', () => {
  const s0 = applyKanban(
    createState({ scopes: [] }),
    {
      data: {
        boards: [
          { board_id: 'b1', cards: [{ card_id: 'c1', title: 't', status: 'open' }] },
          { board_id: 'b2', cards: [] },
        ],
      },
    },
    'board_list',
  );
  const s1 = selectKanbanBoard(s0, 'b2');
  assert.equal(s1.assets.kanban.selectedBoardId, 'b2');
  assert.equal(s1.assets.kanban.cards.length, 0);
  assert.equal(s1.assets.kanban.selectedCard, null);
});

test('getSelectedKanbanBoard returns the selected board or null', () => {
  const s0 = selectKanbanBoard(
    applyKanban(
      createState({ scopes: [] }),
      { data: { boards: [{ board_id: 'b1', cards: [] }] } },
      'board_list',
    ),
    'b1',
  );
  assert.equal(getSelectedKanbanBoard(s0).board_id, 'b1');
  assert.equal(getSelectedKanbanBoard(createState({ scopes: [] })), null);
});

// ---- state: armed transition (V-8) ----

test('armKanbanTransition records the arm with a 30s expiry', () => {
  const s1 = armKanbanTransition(createState({ scopes: [] }), ' c1 ', ' claim ', 1000);
  assert.deepEqual(s1.assets.kanbanTransitionArmed, {
    cardId: 'c1',
    transition: 'claim',
    until: 31000,
  });
});

test('armKanbanTransition requires a card id and a verb', () => {
  const noId = armKanbanTransition(createState({ scopes: [] }), '', 'claim', 1000);
  assert.equal(noId.assets.kanbanTransitionArmed, null);
  const noVerb = armKanbanTransition(createState({ scopes: [] }), 'c1', '', 1000);
  assert.equal(noVerb.assets.kanbanTransitionArmed, null);
});

test('confirmKanbanTransition passes only for a matching, unexpired arm', () => {
  const armed = armKanbanTransition(createState({ scopes: [] }), 'c1', 'claim', 1000);
  assert.equal(confirmKanbanTransition(armed, 'c1', 'claim', 1000), true);
  assert.equal(confirmKanbanTransition(armed, 'c2', 'claim', 1000), false);
  assert.equal(confirmKanbanTransition(armed, 'c1', 'done', 1000), false);
  assert.equal(confirmKanbanTransition(armed, 'c1', 'claim', 310001), false);
  assert.equal(confirmKanbanTransition(createState({ scopes: [] }), 'c1', 'claim', 1000), false);
});
