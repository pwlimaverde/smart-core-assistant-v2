import 'package:dependencies_module/dependencies_module.dart' hide Tenant;

import '../../../tenants/domain/model/tenant.dart';
import '../../domain/model/evolution_connection_result.dart';
import '../controllers/evolution_controller.dart';
import '../../../../shared/widgets/admin_drawer.dart';

class EvolutionPage extends StatefulWidget {
  const EvolutionPage({super.key});

  @override
  State<EvolutionPage> createState() => _EvolutionPageState();
}

class _EvolutionPageState extends State<EvolutionPage> {
  late final EvolutionController _controller;
  final Map<String, EvolutionConnectionResult?> _testResults = {};
  final Map<String, bool> _loadingStates = {};

  @override
  void initState() {
    super.initState();
    _controller = inject<EvolutionController>();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _controller.fetchTenants();
    });
  }

  Future<void> _testConnection(String tenantId) async {
    setState(() {
      _loadingStates[tenantId] = true;
      _testResults[tenantId] = null;
    });

    final res = await _controller.testConnection(tenantId);

    if (mounted) {
      setState(() {
        _loadingStates[tenantId] = false;
        switch (res) {
          case Success(:final value):
            _testResults[tenantId] = value;
          case Failure(:final error):
            _testResults[tenantId] = EvolutionConnectionResult(
              status: 'error',
              errorMessage: ErrorMessageMapper.map(error),
            );
        }
      });
    }
  }

  /// P9 — ensaia o provedor de IA do tenant e conta o resultado.
  Future<void> _testarIa(String tenantId) async {
    final messenger = ScaffoldMessenger.of(context);
    messenger.showSnackBar(
      const SnackBar(content: Text('Testando o provedor de IA…')),
    );
    final res = await _controller.testarIa(tenantId);
    if (!mounted) return;
    messenger.hideCurrentSnackBar();
    final texto = switch (res) {
      Success(:final value) when value.ok =>
        'IA respondendo: ${value.latenciaMs} ms, vetor de ${value.dimensoes}.',
      Success(:final value) => 'A IA não respondeu: ${value.erro}',
      Failure(:final error) => ErrorMessageMapper.map(error),
    };
    messenger.showSnackBar(SnackBar(content: Text(texto)));
  }

  @override
  Widget build(BuildContext context) {
    return AppScaffold(
      title: 'Conexões Evolution API',
      drawer: const AdminDrawer(),
      actions: [
        IconButton(
          icon: const Icon(Icons.refresh),
          tooltip: 'Recarregar Tenants',
          onPressed: _controller.fetchTenants,
        ),
      ],
      body: Padding(
        padding: const EdgeInsets.all(24.0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              'Garantia de Conectividade',
              style: Theme.of(
                context,
              ).textTheme.headlineMedium?.copyWith(fontWeight: FontWeight.bold),
            ),
            const SizedBox(height: 8),
            Text(
              'Verifique a integridade e o estado de conexão das instâncias do WhatsApp integradas via Evolution API.',
              style: Theme.of(
                context,
              ).textTheme.bodyMedium?.copyWith(color: context.colors.fgMuted),
            ),
            const SizedBox(height: 24),
            Expanded(
              child: ViewStateBuilder<EvolutionController, List<Tenant>>(
                controller: _controller,
                onError: (context, error) => AppErrorView(
                  message: error.message,
                  onRetry: _controller.fetchTenants,
                ),
                onSuccess: (context, tenants) {
                  if (tenants.isEmpty) {
                    return const Center(
                      child: Text('Nenhum tenant cadastrado.'),
                    );
                  }
                  return _buildTenantsTable(tenants);
                },
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildTenantsTable(List<Tenant> tenants) {
    final isDark = Theme.of(context).brightness == Brightness.dark;

    return SingleChildScrollView(
      scrollDirection: Axis.vertical,
      child: AppCard(
        padding: const EdgeInsets.all(16),
        child: SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: ConstrainedBox(
            constraints: BoxConstraints(
              minWidth: MediaQuery.of(context).size.width - 100,
            ),
            child: DataTable(
              headingRowColor: WidgetStateProperty.all(
                isDark ? context.colors.fgMuted : context.colors.fgMuted,
              ),
              columns: const [
                DataColumn(
                  label: Text(
                    'Nome do Tenant',
                    style: TextStyle(fontWeight: FontWeight.bold),
                  ),
                ),
                DataColumn(
                  label: Text(
                    'Slug',
                    style: TextStyle(fontWeight: FontWeight.bold),
                  ),
                ),
                DataColumn(
                  label: Text(
                    'Status do Tenant',
                    style: TextStyle(fontWeight: FontWeight.bold),
                  ),
                ),
                DataColumn(
                  label: Text(
                    'Status de Conexão WhatsApp',
                    style: TextStyle(fontWeight: FontWeight.bold),
                  ),
                ),
                DataColumn(
                  label: Text(
                    'Ações',
                    style: TextStyle(fontWeight: FontWeight.bold),
                  ),
                ),
              ],
              rows: tenants.map((tenant) {
                final isLoading = _loadingStates[tenant.id] ?? false;
                final result = _testResults[tenant.id];

                return DataRow(
                  cells: [
                    DataCell(Text(tenant.name)),
                    DataCell(Text(tenant.slug)),
                    DataCell(
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 8,
                          vertical: 4,
                        ),
                        decoration: BoxDecoration(
                          color: tenant.active
                              ? context.colors.success.withValues(alpha: 0.1)
                              : context.colors.danger.withValues(alpha: 0.1),
                          borderRadius: BorderRadius.circular(12),
                        ),
                        child: Text(
                          tenant.active ? 'Ativo' : 'Inativo',
                          style: TextStyle(
                            color: tenant.active
                                ? context.colors.success
                                : context.colors.danger,
                            fontWeight: FontWeight.bold,
                            fontSize: 12,
                          ),
                        ),
                      ),
                    ),
                    DataCell(_buildConnectionStatusWidget(isLoading, result)),
                    DataCell(
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          ElevatedButton.icon(
                            icon: isLoading
                                ? SizedBox(
                                    width: 14,
                                    height: 14,
                                    child: CircularProgressIndicator(
                                      strokeWidth: 2,
                                      valueColor: AlwaysStoppedAnimation<Color>(
                                        Theme.of(context).colorScheme.onPrimary,
                                      ),
                                    ),
                                  )
                                : const Icon(Icons.sync_alt, size: 16),
                            label: Text(
                              isLoading
                                  ? 'Testando...'
                                  : 'Testar Conectividade',
                            ),
                            onPressed: isLoading
                                ? null
                                : () => _testConnection(tenant.id),
                            style: ElevatedButton.styleFrom(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 12,
                                vertical: 8,
                              ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          // P9 — o `test-connection` da v1 para a IA. Chave
                          // expirada só aparecia quando o bot parava.
                          OutlinedButton.icon(
                            icon: const Icon(
                              Icons.psychology_outlined,
                              size: 16,
                            ),
                            label: const Text('Testar IA'),
                            onPressed: () => _testarIa(tenant.id),
                          ),
                        ],
                      ),
                    ),
                  ],
                );
              }).toList(),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildConnectionStatusWidget(
    bool isLoading,
    EvolutionConnectionResult? result,
  ) {
    if (isLoading) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          SizedBox(
            width: 14,
            height: 14,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          SizedBox(width: 8),
          Text(
            'Consultando API...',
            style: TextStyle(fontSize: 13, color: context.colors.fgMuted),
          ),
        ],
      );
    }

    if (result == null) {
      return Text(
        'Não testado',
        style: TextStyle(color: context.colors.fgMuted),
      );
    }

    Color color;
    String text;
    IconData icon;

    switch (result.status.toLowerCase()) {
      case 'open':
        color = context.colors.success;
        text = 'CONECTADO (OPEN)';
        icon = Icons.check_circle;
        break;
      case 'connecting':
        color = context.colors.warning;
        text = 'CONECTANDO...';
        icon = Icons.hourglass_empty;
        break;
      case 'close':
        color = context.colors.fgMuted;
        text = 'DESCONECTADO (CLOSE)';
        icon = Icons.cancel;
        break;
      case 'error':
      default:
        color = context.colors.danger;
        text = 'ERRO API';
        icon = Icons.error_outline;
        break;
    }

    return Tooltip(
      message: result.errorMessage.isNotEmpty ? result.errorMessage : text,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, color: color, size: 16),
          const SizedBox(width: 6),
          Text(
            text,
            style: TextStyle(
              color: color,
              fontWeight: FontWeight.bold,
              fontSize: 12,
            ),
          ),
        ],
      ),
    );
  }
}
