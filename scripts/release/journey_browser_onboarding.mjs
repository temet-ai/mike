/** Installed project onboarding using only the public, synthetic-session assignment API.
 * The projects exist only as names in the fixture's own database, never as folders.
 */
export const PROJECTS = ['release-browser-alpha', 'release-browser-beta'];
export const ONBOARDING_CHECKS = ['projects_empty_onboarding', 'projects_single_listed',
  'projects_multiple_listed', 'project_page_reload'];
function requireValue(value) { if (!value) throw new Error('onboarding check failed'); }
export function validateProjects(rows, expected) {
  requireValue(Array.isArray(rows) && rows.length === expected.length &&
    rows.every(row => row && typeof row.custom_name === 'string'));
  const actual = rows.map(row => row.custom_name);
  requireValue(new Set(actual).size === actual.length &&
    JSON.stringify([...actual].sort()) === JSON.stringify([...expected].sort()));
  return actual;
}
export function projectPageUrl(base, projectUuid) {
  return `${base}/projects/${encodeURIComponent(projectUuid)}`;
}
export function projectPageMatches(raw, base, projectUuid) {
  try {
    const url = new URL(raw);
    return url.origin === base && url.pathname === new URL(projectPageUrl(base, projectUuid)).pathname &&
      !url.username && !url.password && !url.hash && !url.search;
  } catch { return false; }
}
export async function onboardingChecks(page, spec, helpers) {
  const { ownedHttp, waitFor, stage } = helpers;
  const base = `http://127.0.0.1:${spec.ports[2]}`;
  const rows = () => ownedHttp(spec.ports[1], '/api/projects').then(JSON.parse);
  const listed = page.locator('[data-slot="projects-list"] [data-slot="project-row"]');
  const heading = page.locator('[data-slot="project-detail-custom-name"]');
  async function gotoProjects() {
    const response = await page.goto(`${base}/projects`, { waitUntil: 'domcontentloaded' });
    const actual = new URL(page.url());
    requireValue(response?.status() === 200 && actual.origin === base && actual.pathname === '/projects');
  }
  async function showsList(name) {
    await waitFor(async () => await listed.count() === 1 &&
      (await listed.locator('[data-slot="project-row-path"]').innerText()).trim().startsWith(name));
    requireValue(await page.locator('[data-slot="projects-error"]').count() === 0);
  }
  async function showsProject(name, projectUuid) {
    await waitFor(async () => projectPageMatches(page.url(), base, projectUuid) &&
      await heading.count() === 1 && (await heading.innerText()).trim() === name);
  }
  async function register(name) {
    const value = JSON.parse(await ownedHttp(spec.ports[1], '/api/knowledge/projects',
      JSON.stringify({ name }), spec.session));
    requireValue(typeof value.project_uuid === 'string' && value.project_uuid.length === 36);
    return value.project_uuid;
  }
  async function assign(projectUuid) {
    const value = JSON.parse(await ownedHttp(spec.ports[1], `/api/sessions/${spec.session}/project`,
      JSON.stringify({ project_path: projectUuid }), spec.session, 'PATCH'));
    requireValue(value.session_id === spec.session && value.project_path === `mike:${projectUuid}` &&
      value.project_resolution === 'operator');
  }
  stage('BROWSER_ONBOARDING_EMPTY');
  validateProjects(await rows(), []);
  await gotoProjects();
  await page.getByRole('heading', { name: 'No projects captured yet', exact: true }).waitFor();
  requireValue(await listed.count() === 0);
  stage('BROWSER_ONBOARDING_SINGLE');
  const alpha = await register(PROJECTS[0]);
  await assign(alpha);
  validateProjects(await rows(), [PROJECTS[0]]);
  await gotoProjects();
  await showsList(PROJECTS[0]);
  stage('BROWSER_ONBOARDING_MULTIPLE');
  await assign(await register(PROJECTS[1]));
  await assign(alpha);
  validateProjects(await rows(), PROJECTS);
  await gotoProjects();
  await showsList(PROJECTS[0]);
  await waitFor(async () => (await page.locator('[data-slot="projects-empty-hidden-note"]').innerText())
    .startsWith('1 empty project hidden'));
  stage('BROWSER_ONBOARDING_EXPLICIT');
  const opened = await page.goto(projectPageUrl(base, alpha), { waitUntil: 'domcontentloaded' });
  requireValue(opened?.status() === 200);
  await showsProject(PROJECTS[0], alpha);
  const response = await page.reload({ waitUntil: 'domcontentloaded' });
  requireValue(response?.status() === 200);
  await showsProject(PROJECTS[0], alpha);
  await page.goBack({ waitUntil: 'domcontentloaded' });
  await showsList(PROJECTS[0]);
}
