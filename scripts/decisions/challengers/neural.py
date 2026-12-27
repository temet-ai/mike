"""CPU-only neural fits. Every arm starts with the same primary head and batches."""
from contextlib import contextmanager

import torch
from torch import nn
from torch.nn import functional as F

HIDDEN = 48
EMBEDDING = 24
BATCH = 128
EPOCHS = 10


@contextmanager
def single_thread():
    previous = torch.get_num_threads()
    torch.set_num_threads(1)
    try:
        with torch.random.fork_rng(devices=[]), torch.device("cpu"):
            yield
    finally:
        torch.set_num_threads(previous)


def pair_loss(features, labels, family):
    """Contrast same-answer peers against the closest contrary answer in this batch."""
    unit = F.normalize(features, dim=1)
    similarity = unit @ unit.T
    independent = family[:, None] != family[None, :]
    same = labels[:, None] == labels[None, :]
    positive = independent & same
    negative = independent & ~same
    anchors = positive.any(dim=1) & negative.any(dim=1)
    if not anchors.any():
        return None
    # Average over all independent positives. A sibling never supplies
    # either side of a comparison, even when its label differs.
    hardest = similarity.masked_fill(~negative, -torch.inf).amax(dim=1)
    penalty = F.softplus((hardest[anchors, None] - similarity[anchors]) / 0.15)
    return ((penalty * positive[anchors]).sum(dim=1) / positive[anchors].sum(dim=1)).mean()


def batches(task, seed):
    rng = torch.Generator().manual_seed(seed)
    while True:
        for batch in torch.randperm(len(task[0]), generator=rng).split(BATCH):
            yield tuple(column[batch] for column in task)


class Encoder(nn.Module):
    def __init__(self, width, count):
        super().__init__()
        self.input = nn.Sequential(nn.Linear(width, HIDDEN), nn.ReLU())
        self.representation = nn.Sequential(nn.Linear(HIDDEN, EMBEDDING), nn.Tanh())
        self.heads = nn.ModuleList(nn.Linear(EMBEDDING, 1) for _ in range(count))

    def forward(self, x, task=0):
        features = self.representation(self.input(x))
        return self.heads[task](features).flatten(), features


def _train(tasks, seed, *, contrastive=False):
    torch.random.default_generator.manual_seed(seed)
    model = Encoder(tasks[0][0].shape[1], len(tasks))
    params = list(model.parameters())
    optimizer = torch.optim.AdamW(params, lr=0.003)
    streams = [batches(t, seed + i) for i, t in enumerate(tasks)]
    steps = EPOCHS * ((len(tasks[0][0]) + BATCH - 1) // BATCH)
    pairs_seen = False
    for _ in range(steps):
        optimizer.zero_grad(set_to_none=True)
        # Separate streams are the task mask. A head receives gradients
        # only from the rows with a known answer to that question.
        losses = []
        for index, stream in enumerate(streams):
            x, labels, family = next(stream)
            logits, features = model(x, index)
            loss = F.binary_cross_entropy_with_logits(logits, labels)
            if contrastive:
                pairs = pair_loss(features, labels, family)
                if pairs is not None:
                    pairs_seen = True
                    loss = loss + 0.1 * pairs
            losses.append(loss)
        objective = torch.stack(losses).mean()
        objective.backward()
        nn.utils.clip_grad_norm_(params, 2, error_if_nonfinite=True)
        optimizer.step()
    if contrastive and not pairs_seen:
        return None
    return model.eval()


def fit(primary, related, seed, contrastive):
    def tensors(task):
        return tuple(torch.from_numpy(a) for a in task)

    main = [tensors(primary)]
    models = {"mlp": _train(main, seed)}
    if contrastive:
        candidate = _train(main, seed, contrastive=True)
        if candidate is not None:
            models["contrastive"] = candidate
    if related:
        models["multitask"] = _train(main + list(map(tensors, related)), seed)
    return models


@torch.inference_mode()
def probabilities(models, evaluation):
    rows = torch.from_numpy(evaluation)
    return {name: model(rows)[0].sigmoid().numpy() for name, model in models.items()}
