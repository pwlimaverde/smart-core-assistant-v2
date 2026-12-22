import 'dart:async';

import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/cliente.dart';
import '../controllers/clientes_controllers.dart';
import 'dialogo_cliente.dart';

/// F2 (plano 47) — escolher um cliente: buscar, tocar, ou criar um (inclusive
/// pelo CNPJ). Fecha devolvendo o id.
///
/// É o mesmo nas três portas do vínculo: ficha do atendimento, lista e edição
/// do contato.
class SeletorDeCliente extends StatefulWidget {
  final ClientesController controller;

  const SeletorDeCliente({super.key, required this.controller});

  @override
  State<SeletorDeCliente> createState() => _SeletorDeClienteState();
}

class _SeletorDeClienteState extends State<SeletorDeCliente> {
  final _busca = TextEditingController();
  Timer? _debounce;
  List<Cliente> _achados = const [];
  String? _erro;
  bool _buscando = false;
  bool _buscou = false;

  /// Conta as buscas: a resposta de um termo antigo pode chegar depois da do
  /// atual, e só a mais recente mexe na lista.
  int _geracao = 0;

  @override
  void dispose() {
    _debounce?.cancel();
    _busca.dispose();
    super.dispose();
  }

  void _aoDigitar(String texto) {
    _debounce?.cancel();
    final geracao = ++_geracao;
    final termo = texto.trim();
    if (termo.isEmpty) {
      setState(() {
        _achados = const [];
        _buscando = false;
        _buscou = false;
        _erro = null;
      });
      return;
    }
    setState(() => _buscando = true);
    _debounce = Timer(const Duration(milliseconds: 350), () async {
      final res = await widget.controller.procurar(termo);
      if (!mounted || geracao != _geracao) return;
      setState(() {
        _buscando = false;
        _buscou = true;
        switch (res) {
          case Success(:final value):
            _achados = value;
            _erro = null;
          case Failure(:final error):
            _achados = const [];
            _erro = error.message;
        }
      });
    });
  }

  Future<void> _criar() async {
    final id = await cadastrarClienteParaVincular(context, widget.controller);
    if (id != null && mounted) Navigator.of(context).pop(id);
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('Vincular a cliente'),
    content: SizedBox(
      width: 420,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            key: const ValueKey('busca-de-cliente'),
            controller: _busca,
            autofocus: true,
            onChanged: _aoDigitar,
            decoration: const InputDecoration(
              labelText: 'Nome, razão social ou CPF/CNPJ',
              prefixIcon: Icon(Icons.search),
              isDense: true,
            ),
          ),
          if (_buscando) const LinearProgressIndicator(),
          if (_erro != null) ...[
            const SizedBox(height: AppSpacing.sm),
            Text(_erro!, style: TextStyle(color: context.colors.danger)),
          ],
          if (_buscou && !_buscando && _erro == null && _achados.isEmpty) ...[
            const SizedBox(height: AppSpacing.sm),
            const Text('Nenhum cliente encontrado. Crie um novo.'),
          ],
          const SizedBox(height: AppSpacing.xs),
          ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 280),
            child: ListView(
              shrinkWrap: true,
              children: [
                for (final c in _achados)
                  ListTile(
                    key: ValueKey('escolher-cliente-${c.id}'),
                    dense: true,
                    title: Text(c.dados.nomeFantasia),
                    subtitle: c.dados.documentoFormatado.isEmpty
                        ? null
                        : Text(c.dados.documentoFormatado),
                    onTap: () => Navigator.of(context).pop(c.id),
                  ),
              ],
            ),
          ),
        ],
      ),
    ),
    actions: [
      TextButton(
        key: const ValueKey('criar-cliente'),
        onPressed: _criar,
        child: const Text('Criar cliente'),
      ),
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Fechar'),
      ),
    ],
  );
}
