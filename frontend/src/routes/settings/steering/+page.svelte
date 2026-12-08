<script lang="ts">
	import AppliesTag from '$lib/components/ui/applies-tag/applies-tag.svelte';
	import SettingsPage from '$lib/components/settings/SettingsPage.svelte';
	import PageAlarms from '$lib/components/settings/PageAlarms.svelte';
	import GuardQuestionsPanel from '$lib/components/settings/GuardQuestionsPanel.svelte';
	import GuardCalibrationPanel from '$lib/components/settings/GuardCalibrationPanel.svelte';
	import DecisionsSettings from '$lib/components/settings/DecisionsSettings.svelte';
	import DecisionsCalibrationPanel from '$lib/components/settings/DecisionsCalibrationPanel.svelte';
	import {
		getDecisionsCalibration,
		modeSettingKey,
		type DecisionMode,
		type DecisionsCalibration
	} from '$lib/api/decisions';
	import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';

	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { onApiCacheUpdate } from '$lib/stores/cache/apiCache.svelte';
	import SettingsSection from '$lib/components/settings/SettingsSection.svelte';
	import ModelTable from '$lib/components/settings/ModelTable.svelte';
	import ModelPickerPopover from '$lib/components/settings/ModelPickerPopover.svelte';
	import SettingRow from '$lib/components/settings/SettingRow.svelte';
	import NotRunOnLine from '$lib/components/settings/NotRunOnLine.svelte';
	import { helpFor } from '$lib/help/helpContent';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { SETTING_APPLIES } from '$lib/settings/settingApplies';
	import { Button } from '$lib/components/ui/button';
	import { Switch } from '$lib/components/ui/switch';
	import { Select, type SelectOption } from '$lib/components/ui/select';
	import { Plus, TriangleAlert } from '@lucide/svelte';
	import { ApiError } from '$lib/api';
	import { getLlmProviders } from '$lib/api/setup';
	import type { LlmProvider, LlmProvidersResponse } from '$lib/api/setup';
	import { modelRefs, normalizeRef, providerOf, tierDefault } from '$lib/settings/setupModels';
	import {
		getFeatures,
		getSettings,
		patchFeature,
		patchSetting,
		toggleAppliesNote
	} from '$lib/api/settings';
	import type { FeatureDto, SettingMeta, SettingValue } from '$lib/api/settings';
	import { getOpenRouterUsage } from '$lib/api/usage';
	import type { OpenRouterUsageDto } from '$lib/api/usage';
	import { listSteerers, patchSteerer, listModels, setAllSteererModels } from '$lib/api/steering';
	import type { SteererDto, ModelEntry } from '$lib/types';
	import type { SteeringPageData } from './+page';

	const { data }: { data: SteeringPageData } = $props();

	let features = $state<FeatureDto[]>([]);
	let loadError = $state<string | null>(null);
	let settings = $state<SettingMeta[]>([]);
	let settingsLoadError = $state<string | null>(null);
	let rowLoading = $state<Record<string, boolean>>({});
	let rowError = $state<Record<string, string | null>>({});
	let settingRowLoading = $state<Record<string, boolean>>({});
	let settingRowError = $state<Record<string, string | null>>({});
	let openrouterUsage = $state<OpenRouterUsageDto | null>(null);
	let openrouterUsageError = $state<string | null>(null);
	let steerers = $state<SteererDto[]>([]);
	let steerersLoadError = $state<string | null>(null);
	let fleetToggleLoading = $state<Record<number, boolean>>({});
	let fleetToggleError = $state<Record<number, string | null>>({});
	let fleetModelLoading = $state<Record<number, boolean>>({});
	let fleetModelError = $state<Record<number, string | null>>({});
	let bulkModelLoading = $state(false);
	let bulkModelError = $state<string | null>(null);
	let bulkModelResult = $state<string | null>(null);
	let models = $state<ModelEntry[]>([]);
	let modelsLoading = $state(false);
	let modelsLoadError = $state<string | null>(null);
	let providers = $state<LlmProvidersResponse | null>(null);
	let providersError = $state<string | null>(null);
	// Set only by picking OpenRouter in the provider list. It shows the paid catalogue; nothing is saved until a row is chosen.
	let openrouterBrowse = $state(false);
	let calibration = $state<DecisionsCalibration | null>(null);
	let calibrationError = $state<string | null>(null);
	let savingPoints = $state<string[]>([]);
	let pointErrors = $state<Record<string, string | null>>({});

	$effect(() => {
		features = data.features ?? [];
		loadError = data.loadError;
		settings = data.settings ?? [];
		settingsLoadError = data.settingsLoadError;
		steerers = data.steerers ?? [];
		steerersLoadError = data.steerersLoadError ?? null;
		models = data.models ?? [];
		modelsLoadError = data.modelsLoadError;
	});

	onMount(() => {
		if (data.loadError !== null) void loadFeatures();
		if (data.settingsLoadError !== null) void loadSettings();
		if (data.steerersLoadError !== null) void loadFleet();
		if (data.modelsLoadError !== null) void loadModels();
		void loadOpenRouterUsage();
		void loadProviders();
		void loadCalibration();
		const e = onApiCacheUpdate(
			'/api/decisions/calibration',
			() => {
				void loadCalibration();
			},
			{ prefix: true }
		);
		const a = onApiCacheUpdate(
			'/api/settings/features',
			() => {
				void loadFeatures();
			},
			{ prefix: true }
		);
		const b = onApiCacheUpdate(
			'/api/settings',
			() => {
				void loadSettings();
			},
			{ prefix: true }
		);
		const c = onApiCacheUpdate(
			'/api/steerers',
			() => {
				void loadFleet();
			},
			{ prefix: true }
		);
		const d = onApiCacheUpdate(
			'/api/usage/openrouter',
			() => {
				void loadOpenRouterUsage();
			},
			{ prefix: true }
		);
		return () => {
			a();
			b();
			c();
			d();
			e();
		};
	});

	async function loadCalibration(): Promise<void> {
		calibrationError = null;
		try {
			calibration = await getDecisionsCalibration();
		} catch (err) {
			calibrationError = err instanceof ApiError ? err.message : String(err);
		}
	}
	async function handleModeChange(point: string, mode: DecisionMode): Promise<void> {
		savingPoints = [...savingPoints, point];
		pointErrors = { ...pointErrors, [point]: null };
		try {
			await patchSetting(modeSettingKey(point), mode);
			await invalidateApiCache('/api/decisions/calibration');
			await loadCalibration();
		} catch (err) {
			pointErrors = {
				...pointErrors,
				[point]: err instanceof ApiError ? err.message : String(err)
			};
		} finally {
			savingPoints = savingPoints.filter((p) => p !== point);
		}
	}

	async function loadFeatures(): Promise<void> {
		loadError = null;
		try {
			features = await getFeatures();
		} catch (err) {
			loadError = err instanceof ApiError ? err.message : String(err);
		}
	}
	async function loadSettings(): Promise<void> {
		settingsLoadError = null;
		try {
			const r = await getSettings();
			settings = r.settings;
		} catch (err) {
			settingsLoadError = err instanceof ApiError ? err.message : String(err);
		}
	}
	async function loadFleet(): Promise<void> {
		steerersLoadError = null;
		try {
			steerers = await listSteerers();
		} catch (err) {
			steerersLoadError = err instanceof ApiError ? err.message : String(err);
		}
	}
	async function loadModels(): Promise<void> {
		modelsLoadError = null;
		modelsLoading = true;
		try {
			const resp = await listModels();
			if (resp === null) {
				modelsLoadError = 'Failed to load models from OpenRouter.';
				models = [];
			} else {
				models = resp.models;
			}
		} catch (err) {
			modelsLoadError = err instanceof ApiError ? err.message : String(err);
			models = [];
		} finally {
			modelsLoading = false;
		}
	}
	async function loadProviders(): Promise<void> {
		providersError = null;
		try {
			providers = await getLlmProviders();
		} catch (err) {
			providersError = err instanceof ApiError ? err.message : String(err);
		}
	}
	async function loadOpenRouterUsage(): Promise<void> {
		openrouterUsageError = null;
		try {
			openrouterUsage = await getOpenRouterUsage();
		} catch (err) {
			openrouterUsageError = err instanceof ApiError ? err.message : String(err);
		}
	}

	async function handleFeatureToggle(key: string, newValue: boolean): Promise<void> {
		const previous = features.find((f) => f.key === key)?.enabled ?? true;
		features = features.map((f) => (f.key === key ? { ...f, enabled: newValue } : f));
		rowLoading = { ...rowLoading, [key]: true };
		rowError = { ...rowError, [key]: null };
		try {
			const saved = await patchFeature(key, newValue);
			features = features.map((f) => (f.key === key ? { ...f, ...saved } : f));
		} catch (err) {
			features = features.map((f) => (f.key === key ? { ...f, enabled: previous } : f));
			rowError = { ...rowError, [key]: err instanceof ApiError ? err.message : String(err) };
		} finally {
			rowLoading = { ...rowLoading, [key]: false };
		}
	}
	async function handleSettingSave(key: string, value: SettingValue): Promise<void> {
		const previous = settings.find((s) => s.key === key);
		if (!previous) return;
		if (previous.kind === 'bool')
			settings = settings.map((s) => (s.key === key ? { ...s, value } : s));
		settingRowLoading = { ...settingRowLoading, [key]: true };
		settingRowError = { ...settingRowError, [key]: null };
		try {
			const saved = await patchSetting(key, value);
			settings = settings.map((s) => (s.key === key ? { ...s, ...saved } : s));
		} catch (err) {
			if (previous.kind === 'bool')
				settings = settings.map((s) => (s.key === key ? { ...s, value: previous.value } : s));
			settingRowError = {
				...settingRowError,
				[key]: err instanceof ApiError ? err.message : String(err)
			};
		} finally {
			settingRowLoading = { ...settingRowLoading, [key]: false };
		}
	}
	async function toggleSteererEnabled(s: SteererDto): Promise<void> {
		const id = s.id;
		const newEnabled = !s.enabled;
		steerers = steerers.map((x) => (x.id === id ? { ...x, enabled: newEnabled } : x));
		fleetToggleLoading = { ...fleetToggleLoading, [id]: true };
		fleetToggleError = { ...fleetToggleError, [id]: null };
		try {
			const envelope = await patchSteerer(id, { enabled: newEnabled });
			steerers = steerers.map((x) => (x.id === id ? envelope.steerer : x));
		} catch (err) {
			steerers = steerers.map((x) => (x.id === id ? { ...x, enabled: s.enabled } : x));
			fleetToggleError = {
				...fleetToggleError,
				[id]: err instanceof ApiError ? err.message : String(err)
			};
		} finally {
			fleetToggleLoading = { ...fleetToggleLoading, [id]: false };
		}
	}

	function effectiveModel(s: SteererDto): string {
		if (s.effective_model) return s.effective_model;
		if (s.model) return s.model;
		return settingStr('steerer.model') || '—';
	}
	function isInherited(s: SteererDto): boolean {
		return s.model_inherited ?? s.model === '';
	}

	function modelHierarchyHint(s: SteererDto): string {
		const fleetDefault = settingStr('steerer.model') || '(no fleet default set)';
		if (isInherited(s)) {
			return `No model stored for this steerer — it inherits the fleet default, currently ${fleetDefault}.`;
		}
		return `Stored override: ${s.model || effectiveModel(s)}. The fleet default is ${fleetDefault}; this steerer ignores it.`;
	}

	async function changeSteererModel(s: SteererDto, newModel: string): Promise<void> {
		const id = s.id;
		const previous = s.model;
		steerers = steerers.map((x) => (x.id === id ? { ...x, model: newModel } : x));
		fleetModelLoading = { ...fleetModelLoading, [id]: true };
		fleetModelError = { ...fleetModelError, [id]: null };
		try {
			const envelope = await patchSteerer(id, { model: newModel });
			steerers = steerers.map((x) => (x.id === id ? envelope.steerer : x));
		} catch (err) {
			steerers = steerers.map((x) => (x.id === id ? { ...x, model: previous } : x));
			fleetModelError = {
				...fleetModelError,
				[id]: err instanceof ApiError ? err.message : String(err)
			};
		} finally {
			fleetModelLoading = { ...fleetModelLoading, [id]: false };
		}
	}

	async function handleBulkModel(model: string): Promise<void> {
		bulkModelLoading = true;
		bulkModelError = null;
		bulkModelResult = null;
		try {
			const resp = await setAllSteererModels(model);
			bulkModelResult = `Set ${resp.count} steerer${resp.count === 1 ? '' : 's'} to ${model === '' ? 'inherit the default' : model}.`;
			await loadFleet();
		} catch (err) {
			bulkModelError = err instanceof ApiError ? err.message : String(err);
		} finally {
			bulkModelLoading = false;
		}
	}

	function triggerLabel(tp: string | undefined): string {
		return tp === 'user_prompt' ? 'user prompt' : 'response';
	}
	function invocationLabel(inv: string | undefined): string {
		return inv === 'pattern' ? 'pattern pre-filter' : 'every turn';
	}

	/** What every steerer shares, said once in the section header; a row names only what differs. */
	const fleetTriggers = $derived(new Set(steerers.map((s) => triggerLabel(s.trigger_point))));
	const commonTrigger = $derived(fleetTriggers.size === 1 ? [...fleetTriggers][0]! : null);
	const commonInvocation = $derived.by(() => {
		const counts: Record<string, number> = {};
		for (const s of steerers) {
			const label = invocationLabel(s.invocation);
			counts[label] = (counts[label] ?? 0) + 1;
		}
		const top = Object.entries(counts).sort((a, b) => b[1] - a[1])[0];
		return top && top[1] * 2 > steerers.length ? top[0] : null;
	});
	function fleetMeta(s: SteererDto): string {
		const trigger = triggerLabel(s.trigger_point);
		const invocation = invocationLabel(s.invocation);
		return [
			trigger === commonTrigger ? null : trigger,
			invocation === commonInvocation ? null : invocation
		]
			.filter((part): part is string => part !== null)
			.join(' · ');
	}

	const byKey = $derived(new Map(settings.map((s) => [s.key, s])));
	const featureByKey = $derived(new Map(features.map((f) => [f.key, f])));
	const steererFeature = $derived(featureByKey.get('steerer') ?? null);
	function settingStr(key: string): string {
		const s = byKey.get(key);
		return typeof s?.value === 'string' ? s.value : '';
	}
	function appliesFor(key: string): string | undefined {
		return features.find((f) => f.key === key)?.applies;
	}
	const openrouterConfigured = $derived(openrouterUsage?.configured === true);
	const storedModel = $derived(settingStr('steerer.model').trim());
	const storedProvider = $derived(storedModel === '' ? '' : providerOf(storedModel));
	const providerList = $derived(
		(providers?.providers ?? []).filter((p): p is LlmProvider => p.available)
	);
	// The provider whose models are on show: the stored model's, unless OpenRouter was picked to browse.
	const shownProvider = $derived(
		openrouterBrowse ? 'openrouter' : storedProvider || (providerList[0]?.id ?? '')
	);
	const usesOpenRouter = $derived(shownProvider === 'openrouter');
	// Only a stored OpenRouter model needs the OpenRouter key; claude/, codex/ and agy/ models run on the user's own plan.
	const steererGated = $derived(storedProvider === 'openrouter' && !openrouterConfigured);
	const tableGated = $derived(usesOpenRouter && !openrouterConfigured);
	const providerOptions = $derived<SelectOption[]>([
		...providerList.map((p) => ({ value: p.id, label: p.label })),
		...(shownProvider !== '' && !providerList.some((p) => p.id === shownProvider)
			? [{ value: shownProvider, label: `${shownProvider} (not available here)`, disabled: true }]
			: [])
	]);
	const modelOptions = $derived.by<SelectOption[]>(() => {
		const entry = providerList.find((p) => p.id === shownProvider);
		const labels = new Map(entry?.models.map((m) => [m.ref, m.label]) ?? []);
		const refs = modelRefs(entry);
		const options = refs.map((ref) => ({ value: ref, label: labels.get(ref) ?? ref }));
		return storedModel === '' || storedProvider !== shownProvider || refs.includes(storedModel)
			? options
			: [{ value: storedModel, label: storedModel }, ...options];
	});
	const providerLabel = $derived(
		providerList.find((p) => p.id === shownProvider)?.label ?? shownProvider
	);
	const steererDescription = $derived(
		storedProvider === 'openrouter'
			? 'Checks each turn of an enrolled session and nudges it back while it is still running. Needs an OpenRouter key.'
			: 'Checks each turn of an enrolled session and nudges it back while it is still running.'
	);

	function changeProvider(provider: string): void {
		if (provider === 'openrouter') {
			openrouterBrowse = true;
			return;
		}
		openrouterBrowse = false;
		if (provider === storedProvider) return;
		const model = normalizeRef(
			provider,
			tierDefault(
				providerList.find((p) => p.id === provider),
				settings,
				'strong'
			)
		);
		if (model !== '') void handleSettingSave('steerer.model', model);
	}
	function selectOpenRouterModel(id: string): void {
		openrouterBrowse = false;
		void handleSettingSave('steerer.model', id);
	}
	const gateHint = $derived(
		openrouterUsage === null && openrouterUsageError === null
			? 'Checking your OpenRouter key…'
			: 'Configure your OpenRouter key in Integrations to enable the steerer.'
	);
</script>

<svelte:head><title>Steering — Settings — mike</title></svelte:head>

<SettingsPage
	title="Steering"
	current="/settings/steering"
	hint="The steerer fleet checks each turn of an enrolled session and nudges it back when it drifts. The judges are on the Workers page."
	loadErrors={[
		loadError === null ? null : `Features: ${loadError}`,
		settingsLoadError === null ? null : `Settings: ${settingsLoadError}`
	]}
	onRetry={() => {
		void loadFeatures();
		void loadSettings();
		if (modelsLoadError !== null) void loadModels();
	}}
>
	<DecisionsSettings
		{features}
		{settings}
		rowLoading={{ ...rowLoading, ...settingRowLoading }}
		rowError={{ ...rowError, ...settingRowError }}
		onToggleFeature={(key, enabled) => void handleFeatureToggle(key, enabled)}
		onSaveSetting={(key, value) => void handleSettingSave(key, value)}
	/>
	<DecisionsCalibrationPanel
		{calibration}
		loadError={calibrationError}
		onRetry={() => void loadCalibration()}
		onModeChange={(point, mode) => void handleModeChange(point, mode)}
		{savingPoints}
		rowErrors={pointErrors}
	/>
	<GuardQuestionsPanel />
	<GuardCalibrationPanel />

	{#if usesOpenRouter}
		<div class="st-env" data-augmented-ui="tl-clip br-clip border">
			<div class="st-env-status" aria-live="polite">
				<span class="st-env-dot" class:st-env-dot--ok={openrouterConfigured} aria-hidden="true"
				></span>
				<span class="st-env-label">
					OpenRouter API key:
					{#if openrouterUsageError !== null}
						<span class="st-env-missing">could not check ({openrouterUsageError})</span>
					{:else if openrouterUsage === null}
						<span class="st-env-missing">checking…</span>
					{:else if openrouterConfigured}
						<span class="st-env-ok">
							configured — <a href={resolve('/settings/integrations')} class="st-env-link">
								manage in Integrations
							</a>
						</span>
					{:else}
						<span class="st-env-missing">
							not configured — <a href={resolve('/settings/integrations')} class="st-env-link">
								set it up in Integrations
							</a>
						</span>
					{/if}
				</span>
			</div>
		</div>
	{/if}

	{#if steererFeature !== null}
		{@const applyNote = appliesFor('steerer') ? toggleAppliesNote(appliesFor('steerer')!) : null}
		<SettingsSection
			title="Steerer"
			id="steerer"
			help="{steererDescription} It acts on live sessions.{applyNote ? ` ${applyNote.detail}` : ''}"
		>
			{#snippet action()}
				<Switch
					bind:checked={
						() => steererFeature.enabled,
						() => void handleFeatureToggle('steerer', !steererFeature.enabled)
					}
					aria-label="Enable steerer"
					disabled={steererGated}
				/>
			{/snippet}
			{#if modelsLoadError !== null}
				<div class="st-load-error" role="alert">
					<p class="st-err-msg">Could not load models: {modelsLoadError}</p>
					<span class="st-retry-backing">
						<button
							type="button"
							class="st-retry"
							data-augmented-ui="tr-clip bl-clip border"
							onclick={() => void loadModels()}
						>
							Retry
						</button>
					</span>
				</div>
			{/if}
			<div class="st-model-block">
				<div class="st-model-row">
					<div class="st-model-meta">
						<span class="st-model-label">Model</span>
						<p class="st-model-why">
							{#if usesOpenRouter}
								Judges every turn of an enrolled session, billed per call through OpenRouter.
							{:else}
								Judges every turn of an enrolled session, on your own {providerLabel} plan.
							{/if}
						</p>
					</div>
					{#if providers !== null}
						<div class="st-model-pickers">
							<Select
								label="Provider"
								value={shownProvider}
								options={providerOptions}
								disabled={steererGated || (settingRowLoading['steerer.model'] ?? false)}
								onchange={(event) =>
									changeProvider((event.currentTarget as HTMLSelectElement).value)}
							/>
							{#if !usesOpenRouter}
								<Select
									label="Model"
									value={storedProvider === shownProvider ? storedModel : ''}
									options={modelOptions}
									disabled={settingRowLoading['steerer.model'] ?? false}
									onchange={(event) =>
										void handleSettingSave(
											'steerer.model',
											normalizeRef(shownProvider, (event.currentTarget as HTMLSelectElement).value)
										)}
								/>
							{/if}
						</div>
					{/if}
				</div>
				{#if providers === null}
					<p
						class={providersError === null ? 'st-model-why' : 'st-model-err'}
						role={providersError === null ? undefined : 'alert'}
					>
						{providersError === null
							? 'Checking the providers on this machine…'
							: `Could not load the providers on this machine: ${providersError}`}
						{#if storedModel !== ''}Current model: <code>{storedModel}</code>{/if}
					</p>
				{/if}
				{#if usesOpenRouter}
					<ModelTable
						{models}
						currentValue={storedProvider === 'openrouter' ? storedModel : ''}
						loading={modelsLoading}
						saving={settingRowLoading['steerer.model'] ?? false}
						disabled={tableGated}
						onSelect={selectOpenRouterModel}
					/>
				{/if}
				{#if settingRowError['steerer.model']}
					<p class="st-model-err" role="alert">
						Could not save the model: {settingRowError['steerer.model']}
					</p>
				{:else}
					<NotRunOnLine rows={settings.find((s) => s.key === 'steerer.model')?.not_run_on} />
				{/if}
			</div>
			{@render cfg([
				'steerer.request_timeout_secs',
				'steerer.quiet_period_secs',
				'steerer.quiescence_minutes'
			])}
			<div class="st-subsec-head">
				<span>Refocus</span>
				<Tooltip text={SETTING_APPLIES['on_restart']?.detail ?? ''}>
					<AppliesTag>{SETTING_APPLIES['on_restart']?.label}</AppliesTag>
				</Tooltip>
			</div>
			{@render cfg(
				[
					'steerer.refocus.enabled',
					'steerer.refocus.confidence_threshold',
					'steerer.refocus.debounce_turns'
				],
				'on_restart',
				{
					'steerer.refocus.enabled': 'Enabled',
					'steerer.refocus.confidence_threshold': 'Confidence threshold',
					'steerer.refocus.debounce_turns': 'Debounce turns'
				}
			)}
			{#if usesOpenRouter}{@render cfg(['steerer.openrouter_api_key_env'])}{/if}
		</SettingsSection>
		{#if steererGated}<p class="st-gate" role="note">{gateHint}</p>{/if}
	{/if}

	<PageAlarms home="steering" />

	<SettingsSection title="Steerer fleet" id="steerer-fleet" help={helpFor('fleet')?.long}>
		{#snippet action()}
			{#if commonTrigger !== null || commonInvocation !== null}
				<Tooltip text="When each steerer runs. A row names its own timing only when it differs.">
					<span class="st-fleet-common">
						{[commonTrigger, commonInvocation].filter(Boolean).join(' · ')}
					</span>
				</Tooltip>
			{/if}
			<Button variant="outline" size="sm" href={resolve('steering/new?mode=blank')}>
				<Plus size={12} aria-hidden="true" />Create steerer
			</Button>
		{/snippet}
		{#if steerers.length > 0}
			<div class="st-fleet-bulk">
				<span class="st-fleet-bulk-label">Bulk model</span>
				<ModelPickerPopover
					currentValue=""
					allowInherit
					inheritLabel="(reset all to inherit default)"
					triggerLabel={bulkModelLoading ? 'Applying' : 'Set all steerers to'}
					disabled={bulkModelLoading}
					onSelect={(id) => void handleBulkModel(id)}
				/>
				{#if bulkModelResult !== null}<span class="st-fleet-bulk-result">
						{bulkModelResult}
					</span>{/if}
				{#if bulkModelError !== null}<span class="st-fleet-bulk-err" role="alert">
						{bulkModelError}
					</span>{/if}
			</div>
		{/if}

		{#if steerersLoadError !== null}
			<div class="st-load-error" role="alert">
				<p class="st-err-msg">Could not load steerers: {steerersLoadError}</p>
				<span class="st-retry-backing">
					<button
						type="button"
						class="st-retry"
						data-augmented-ui="tr-clip bl-clip border"
						onclick={() => void loadFleet()}
					>
						Retry
					</button>
				</span>
			</div>
		{:else if steerers.length === 0}
			<p class="st-fleet-empty-msg">
				No steerers registered yet. Each one you create will inherit the default model above until
				you give it its own.
			</p>
		{:else}
			{#each steerers as s (s.id)}
				<div class="st-fleet-row">
					<div class="st-fleet-info">
						<span class="st-fleet-name">{s.display_name}</span>
						{#if fleetMeta(s) !== ''}
							<span class="st-fleet-meta">{fleetMeta(s)}</span>
						{/if}
						{#if s.project_path}<span class="st-fleet-scope">{s.project_path}</span>{/if}
						{#if !isInherited(s)}
							<Tooltip text={modelHierarchyHint(s)}>
								<span class="st-fleet-model">{effectiveModel(s)}</span>
							</Tooltip>
						{/if}
					</div>
					<div class="st-fleet-actions">
						{#if fleetToggleError[s.id]}
							<span class="st-fleet-err" role="alert" title={fleetToggleError[s.id] ?? ''}>
								<TriangleAlert size={12} aria-hidden="true" />
							</span>
						{/if}
						{#if fleetModelError[s.id]}
							<span class="st-fleet-err" role="alert" title={fleetModelError[s.id] ?? ''}>
								<TriangleAlert size={12} aria-hidden="true" />
							</span>
						{/if}
						<span class="st-fleet-hover">
							<ModelPickerPopover
								currentValue={s.model}
								allowInherit
								inheritLabel="(inherit default model)"
								triggerLabel="Model"
								disabled={fleetModelLoading[s.id] ?? false}
								onSelect={(id) => void changeSteererModel(s, id)}
							/>
							<a href={resolve(`steering/${s.id}`)} class="st-fleet-edit">Edit</a>
						</span>
						<Switch
							checked={s.enabled}
							aria-label="{s.enabled ? 'Disable' : 'Enable'} {s.display_name}"
							disabled={fleetToggleLoading[s.id] ?? false}
							onclick={() => void toggleSteererEnabled(s)}
						/>
					</div>
				</div>
			{/each}
		{/if}
	</SettingsSection>
</SettingsPage>

{#snippet cfg(keys: string[], baseApplies?: string, titles?: Record<string, string>)}
	<div class="st-cfg-list">
		{#each keys as key (key)}
			{@const s = byKey.get(key)}
			{#if s}
				<SettingRow
					setting={s}
					{baseApplies}
					title={titles?.[key]}
					loading={settingRowLoading[key] ?? false}
					error={settingRowError[key] ?? null}
					disabled={steererGated}
					onSave={(k, v) => void handleSettingSave(k, v)}
				/>
			{/if}
		{/each}
	</div>
{/snippet}

<style>
	.st-subsec-head {
		display: flex;
		align-items: baseline;
		gap: 12px;
		font-family: var(--font-display);
		font-size: max(11px, var(--text-floor, 0px));
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--text-3);
		padding: 10px 20px 6px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.st-env {
		--edge: 8px;
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: linear-gradient(
			135deg,
			var(--status-info-fg) 0%,
			var(--status-info-border) 35%,
			var(--border-default) 70%
		);
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: calc(var(--edge) + 4px) calc(var(--edge) + 6px);
		background: var(--surface-2);
	}
	.st-env-status {
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
	}
	.st-env-dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: var(--text-3);
		flex-shrink: 0;
	}
	.st-env-dot--ok {
		background: var(--status-success-fg);
	}
	.st-env-label {
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		flex: 1 1 auto;
		min-width: 0;
		overflow-wrap: break-word;
	}
	.st-env-ok {
		color: var(--status-success-fg);
	}
	.st-env-missing {
		color: var(--text-3);
	}
	.st-env-link {
		color: var(--text-3);
		text-decoration: underline;
		text-underline-offset: 2px;
		transition: color 0.15s;
	}
	.st-env-link:hover {
		color: var(--text-1);
	}
	.st-env-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
		border-radius: 2px;
	}
	.st-gate {
		margin: 0;
		padding: 6px 12px;
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--status-warning-fg);
		background: var(--status-warning-bg);
		border: 1px solid var(--status-warning-border);
		border-radius: 4px;
		line-height: 1.5;
	}
	.st-cfg-list {
		display: flex;
		flex-direction: column;
	}
	.st-model-block {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 14px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.st-model-row {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 16px;
	}
	.st-model-meta {
		display: flex;
		flex-direction: column;
		gap: 4px;
		flex: 1 1 0;
		min-width: 0;
	}
	.st-model-label {
		font-family: inherit;
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
	}
	.st-model-why {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.6;
	}
	.st-model-pickers {
		display: flex;
		flex-wrap: wrap;
		flex-shrink: 0;
		gap: 12px;
	}
	.st-model-err {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
		line-height: 1.55;
	}

	.st-fleet-row {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.st-fleet-row:last-child {
		border-bottom: none;
	}
	/* Model and Edit show on the row the pointer is over, and on any row holding keyboard focus. */
	.st-fleet-hover {
		display: inline-flex;
		align-items: center;
		gap: 10px;
		opacity: 0;
	}
	.st-fleet-row:hover .st-fleet-hover,
	.st-fleet-row:focus-within .st-fleet-hover {
		opacity: 1;
	}
	.st-fleet-info {
		display: flex;
		align-items: center;
		gap: 8px;
		flex: 1 1 auto;
		min-width: 0;
		flex-wrap: wrap;
	}
	.st-fleet-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
		white-space: nowrap;
	}
	.st-fleet-common {
		margin-inline-end: var(--space-3);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
		cursor: help;
	}
	.st-fleet-meta {
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
	}
	.st-fleet-scope {
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
		font-family: var(--font-mono, monospace);
		overflow-wrap: anywhere;
	}
	.st-fleet-actions {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-shrink: 0;
	}
	.st-fleet-edit {
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	.st-fleet-edit:hover {
		color: var(--text-strong);
	}
	.st-fleet-err {
		display: inline-flex;
		align-items: center;
		color: var(--status-danger-fg);
		cursor: help;
	}
	.st-fleet-empty-msg {
		margin: 0;
		padding: 14px 20px;
		font-size: 13px;
		color: var(--text-3);
		line-height: 1.6;
	}

	.st-fleet-model {
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-2);
		font-family: var(--font-mono, monospace);
		overflow-wrap: anywhere;
	}

	.st-fleet-bulk {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.st-fleet-bulk-label {
		font-size: max(11px, var(--text-floor, 0px));
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--text-3);
	}
	.st-fleet-bulk-result {
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--status-success-fg);
	}
	.st-fleet-bulk-err {
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
	}
</style>
