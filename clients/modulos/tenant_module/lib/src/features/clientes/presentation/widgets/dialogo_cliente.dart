// `hide`: o pacote reexporta o `CartaoCnpj` do contrato gRPC; aqui vale o
// do domínio.
import 'package:dependencies_module/dependencies_module.dart' hide CartaoCnpj;

import '../../domain/model/cartao_cnpj.dart';
import '../../domain/model/cliente.dart';
import '../controllers/clientes_controllers.dart';
import 'cartao_cnpj.dart';

/// B10 (N11 E5) — cadastrar um cliente.
Future<void> abrirCadastroDeCliente(
  BuildContext context,
  ClientesController controller,
) => _abrir(context, controller, null);

/// B10 — corrigir o cadastro de um cliente.
Future<void> abrirEdicaoDeCliente(
  BuildContext context,
  Cliente cliente,
  ClientesController controller,
) => _abrir(context, controller, cliente);

/// F2 (plano 47) — cadastra um cliente e devolve o id; `null` = desistiu.
Future<int?> cadastrarClienteParaVincular(
  BuildContext context,
  ClientesController controller,
) async {
  int? gravado;
  await showDialog<void>(
    context: context,
    builder: (_) => FormularioDeCliente(
      controller: controller,
      aoGravar: (id) => gravado = id,
    ),
  );
  return gravado;
}

/// C4 (plano 44) — corrigir o cadastro com a busca do CNPJ já disparada.
/// `true` quando foi salvo.
Future<bool> abrirEdicaoComBuscaDeCnpj(
  BuildContext context,
  Cliente cliente,
  ClientesController controller,
) async =>
    await showDialog<bool>(
      context: context,
      builder: (_) => FormularioDeCliente(
        controller: controller,
        existente: cliente,
        buscarAoAbrir: true,
      ),
    ) ??
    false;

Future<void> _abrir(
  BuildContext context,
  ClientesController controller,
  Cliente? existente,
) => showDialog<void>(
  context: context,
  builder: (_) =>
      FormularioDeCliente(controller: controller, existente: existente),
);

/// O formulário do cliente, com o "Buscar" do CNPJ (C3, plano 44).
///
/// A busca só habilita com os dígitos verificadores certos (inclusive o CNPJ
/// alfanumérico), preenche os campos vazios, pergunta campo a campo antes de
/// trocar o que já foi digitado (C-D9), mostra o "Cartão CNPJ" somente
/// leitura com fonte e data, sugere o bloco de observações (marcado, mas só
/// gravado ao salvar — C-D7) e avisa da situação não ativa sem bloquear
/// (C-D12). Fonte fora do ar não trava nada: o cadastro manual continua.
class FormularioDeCliente extends StatefulWidget {
  final ClientesController controller;
  final Cliente? existente;

  /// Consulta o CNPJ assim que abre, se ele for válido.
  final bool buscarAoAbrir;

  /// Recebe o id do cliente gravado.
  final void Function(int id)? aoGravar;

  const FormularioDeCliente({
    super.key,
    required this.controller,
    this.existente,
    this.buscarAoAbrir = false,
    this.aoGravar,
  });

  @override
  State<FormularioDeCliente> createState() => _FormularioDeClienteState();
}

class _FormularioDeClienteState extends State<FormularioDeCliente> {
  late final TextEditingController _nomeFantasia;
  late final TextEditingController _razaoSocial;
  late final TextEditingController _cnpj;
  late final TextEditingController _cpf;
  late final TextEditingController _telefone;
  late final TextEditingController _email;
  late final TextEditingController _site;
  late final TextEditingController _ramo;
  late final TextEditingController _observacoes;
  late final TextEditingController _cep;
  late final TextEditingController _logradouro;
  late final TextEditingController _numero;
  late final TextEditingController _complemento;
  late final TextEditingController _bairro;
  late final TextEditingController _cidade;
  late final TextEditingController _uf;
  late final TextEditingController _blocoObservacoes;

  late String _tipo;
  bool _salvando = false;
  String? _erro;

  bool _buscando = false;

  /// Mensagem da última busca que não preencheu nada (fonte fora, não
  /// encontrado, limite). Não bloqueia o cadastro.
  String? _avisoDaBusca;

  /// O resultado da busca feita nesta janela, e o CNPJ (normalizado) a que
  /// ele se refere: trocar o CNPJ depois da busca descarta o cartão.
  ConsultaCnpj? _consulta;
  String _cnpjConsultado = '';

  /// O bloco sugerido entra nas observações ao salvar (marcado por padrão).
  bool _incluirBloco = true;

  List<TextEditingController> get _todos => [
    _nomeFantasia,
    _razaoSocial,
    _cnpj,
    _cpf,
    _telefone,
    _email,
    _site,
    _ramo,
    _observacoes,
    _cep,
    _logradouro,
    _numero,
    _complemento,
    _bairro,
    _cidade,
    _uf,
    _blocoObservacoes,
  ];

  @override
  void initState() {
    super.initState();
    final d = widget.existente?.dados;
    TextEditingController campo(String? valor) =>
        TextEditingController(text: valor ?? '');
    _nomeFantasia = campo(d?.nomeFantasia);
    _razaoSocial = campo(d?.razaoSocial);
    _cnpj = campo(d == null || d.cnpj.isEmpty ? null : formatarCnpj(d.cnpj));
    _cpf = campo(d == null || d.cpf.isEmpty ? null : formatarCpf(d.cpf));
    _telefone = campo(d?.telefone);
    _email = campo(d?.email);
    _site = campo(d?.site);
    _ramo = campo(d?.ramoAtividade);
    _observacoes = campo(d?.observacoes);
    _cep = campo(d?.cep);
    _logradouro = campo(d?.logradouro);
    _numero = campo(d?.numero);
    _complemento = campo(d?.complemento);
    _bairro = campo(d?.bairro);
    _cidade = campo(d?.cidade);
    _uf = campo(d?.uf);
    _blocoObservacoes = campo(null);
    _tipo = d?.tipo.isNotEmpty == true ? d!.tipo : 'pj';
    // O botão "Buscar" acompanha o DV do que está digitado.
    _cnpj.addListener(_aoMudarCnpj);
    if (widget.buscarAoAbrir) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _podeBuscar) _buscar();
      });
    }
  }

  @override
  void dispose() {
    _cnpj.removeListener(_aoMudarCnpj);
    for (final c in _todos) {
      c.dispose();
    }
    super.dispose();
  }

  void _aoMudarCnpj() {
    // Trocar o CNPJ depois da busca: o cartão era de outra empresa.
    final atual = normalizarCnpj(_cnpj.text);
    setState(() {
      if (_consulta != null && atual != _cnpjConsultado) {
        _consulta = null;
        _blocoObservacoes.clear();
      }
    });
  }

  bool get _podeBuscar =>
      widget.controller.podeConsultarCnpj &&
      _tipo == 'pj' &&
      !_buscando &&
      !_salvando &&
      cnpjValido(_cnpj.text);

  Future<void> _buscar({bool atualizar = false}) async {
    final cnpj = normalizarCnpj(_cnpj.text);
    setState(() {
      _buscando = true;
      _avisoDaBusca = null;
    });
    final res = await widget.controller.consultarCnpj(
      cnpj,
      atualizar: atualizar,
    );
    if (!mounted) return;
    switch (res) {
      case Failure(:final error):
        setState(() {
          _buscando = false;
          _avisoDaBusca = error.message;
        });
      case Success(:final value):
        if (!value.encontrado || value.cartao == null) {
          setState(() {
            _buscando = false;
            _avisoDaBusca =
                'CNPJ não encontrado nas fontes públicas; preencha '
                'manualmente.';
          });
          return;
        }
        await _aplicar(value, cnpj);
    }
  }

  Future<void> _aplicar(ConsultaCnpj consulta, String cnpj) async {
    // A consulta já respondeu: o indicador de progresso para aqui. Mantê-lo
    // até o fim deixaria o botão girando atrás da pergunta das divergências
    // (que é modal e pode ficar aberta o tempo que o operador quiser).
    setState(() => _buscando = false);
    final c = consulta.cartao!;
    final campos = <(String, String, TextEditingController, String)>[
      ('razao_social', 'Razão social', _razaoSocial, c.razaoSocial),
      (
        'nome_fantasia',
        'Nome fantasia',
        _nomeFantasia,
        c.nomeFantasia.trim().isNotEmpty ? c.nomeFantasia : c.razaoSocial,
      ),
      ('ramo', 'Ramo de atividade', _ramo, consulta.ramoSugerido),
      ('telefone', 'Telefone', _telefone, c.telefone),
      ('email', 'E-mail', _email, c.email),
      ('cep', 'CEP', _cep, c.cep),
      ('logradouro', 'Logradouro', _logradouro, c.logradouro),
      ('numero', 'Número', _numero, c.numero),
      ('complemento', 'Complemento', _complemento, c.complemento),
      ('bairro', 'Bairro', _bairro, c.bairro),
      ('cidade', 'Cidade', _cidade, c.cidade),
      ('uf', 'UF', _uf, c.uf),
    ];
    final porCampo = {for (final (k, _, ctrl, _) in campos) k: ctrl};
    final plano = planejarPreenchimento([
      for (final (k, rotulo, ctrl, sugerido) in campos)
        SugestaoDeCampo(
          campo: k,
          rotulo: rotulo,
          atual: ctrl.text,
          sugerido: sugerido,
        ),
    ]);
    for (final s in plano.preencher) {
      porCampo[s.campo]!.text = s.sugerido;
    }
    if (plano.divergentes.isNotEmpty) {
      final trocar = await _perguntarDivergencias(plano.divergentes);
      if (!mounted) return;
      for (final s in plano.divergentes) {
        if (trocar.contains(s.campo)) porCampo[s.campo]!.text = s.sugerido;
      }
    }
    setState(() {
      _consulta = consulta;
      _cnpjConsultado = cnpj;
      _incluirBloco = true;
      _blocoObservacoes.text = consulta.observacoesSugeridas;
    });
  }

  /// C-D9 — "substituir X por Y?" por campo. Nada vem marcado: o cadastro pode
  /// estar mais certo que a Receita (endereço de entrega, nome do dia a dia).
  Future<Set<String>> _perguntarDivergencias(
    List<SugestaoDeCampo> divergentes,
  ) async {
    final marcados = <String>{};
    final confirmado = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setLocal) => AlertDialog(
          key: const ValueKey('divergencias-cnpj'),
          title: const Text('Substituir dados do cadastro?'),
          content: SizedBox(
            width: 480,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Text(
                    'A Receita informa outros valores para estes campos. '
                    'Marque os que devem ser substituídos.',
                  ),
                  for (final s in divergentes)
                    CheckboxListTile(
                      key: ValueKey('substituir-${s.campo}'),
                      value: marcados.contains(s.campo),
                      onChanged: (v) => setLocal(() {
                        if (v == true) {
                          marcados.add(s.campo);
                        } else {
                          marcados.remove(s.campo);
                        }
                      }),
                      title: Text(s.rotulo),
                      subtitle: Text(
                        'Substituir "${s.atual}" por "${s.sugerido}"',
                      ),
                    ),
                ],
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(false),
              child: const Text('Manter os atuais'),
            ),
            FilledButton(
              onPressed: () => Navigator.of(ctx).pop(true),
              child: const Text('Substituir marcados'),
            ),
          ],
        ),
      ),
    );
    return confirmado == true ? marcados : <String>{};
  }

  Future<void> _salvar() async {
    if (_nomeFantasia.text.trim().isEmpty) {
      setState(() => _erro = 'Informe o nome do cliente.');
      return;
    }
    if (_tipo == 'pj' &&
        _cnpj.text.trim().isNotEmpty &&
        !cnpjValido(_cnpj.text)) {
      setState(() => _erro = 'CNPJ inválido: confira letras e dígitos.');
      return;
    }
    final navigator = Navigator.of(context);
    setState(() {
      _salvando = true;
      _erro = null;
    });
    // O bloco sugerido só entra agora, e só se continuar marcado.
    final consulta = _consulta;
    final observacoes = consulta != null && _incluirBloco
        ? juntarObservacoes(_observacoes.text, _blocoObservacoes.text)
        : _observacoes.text;
    final anexar =
        _tipo == 'pj' &&
        consulta != null &&
        consulta.encontrado &&
        normalizarCnpj(_cnpj.text) == _cnpjConsultado;
    final falha = await widget.controller.salvar(
      id: widget.existente?.id,
      anexarCartaoCnpj: anexar,
      aoGravar: widget.aoGravar,
      dados: DadosCliente(
        nomeFantasia: _nomeFantasia.text,
        tipo: _tipo,
        // O documento do outro tipo não viaja: trocar de empresa para pessoa
        // não pode deixar um CNPJ velho.
        razaoSocial: _tipo == 'pj' ? _razaoSocial.text : '',
        cnpj: _tipo == 'pj' ? _cnpj.text : '',
        cpf: _tipo == 'pf' ? _cpf.text : '',
        telefone: _telefone.text,
        email: _email.text,
        cargoResponsavel: widget.existente?.dados.cargoResponsavel ?? '',
        site: _site.text,
        ramoAtividade: _ramo.text,
        observacoes: observacoes,
        cep: _cep.text,
        logradouro: _logradouro.text,
        numero: _numero.text,
        complemento: _complemento.text,
        bairro: _bairro.text,
        cidade: _cidade.text,
        uf: _uf.text,
      ),
    );
    if (falha != null) {
      if (mounted) {
        setState(() {
          _salvando = false;
          _erro = falha.message;
        });
      }
      return;
    }
    navigator.pop(true);
  }

  @override
  Widget build(BuildContext context) {
    final existente = widget.existente;
    final consulta = _consulta;
    final cartaoDaBusca = consulta?.cartao;
    // Sem busca nesta janela, o cartão gravado no cliente (se houver).
    final cartaoGravado = existente?.dados.cartao;
    Widget secao(String titulo) => Padding(
      padding: const EdgeInsets.only(top: AppSpacing.md, bottom: AppSpacing.sm),
      child: Text(titulo, style: Theme.of(context).textTheme.titleSmall),
    );
    Widget linha(List<Widget> filhos) => Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final (i, f) in filhos.indexed) ...[
          if (i > 0) const SizedBox(width: AppSpacing.sm),
          Expanded(child: f),
        ],
      ],
    );
    Widget faixa(String texto, Color fundo, Color cor, Key chave) => Container(
      key: chave,
      margin: const EdgeInsets.only(top: AppSpacing.sm),
      padding: const EdgeInsets.all(AppSpacing.sm),
      decoration: BoxDecoration(color: fundo, borderRadius: AppRadius.md),
      child: Text(texto, style: TextStyle(color: cor)),
    );

    return AlertDialog(
      title: Text(existente == null ? 'Novo cliente' : 'Editar cliente'),
      content: SizedBox(
        width: 560,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (_erro != null)
                faixa(
                  _erro!,
                  context.colors.dangerSoft,
                  context.colors.danger,
                  const ValueKey('erro-cliente'),
                ),
              secao('Identificação'),
              SegmentedButton<String>(
                segments: const [
                  ButtonSegment(
                    value: 'pj',
                    label: Text('Empresa'),
                    icon: Icon(Icons.business_outlined),
                  ),
                  ButtonSegment(
                    value: 'pf',
                    label: Text('Pessoa'),
                    icon: Icon(Icons.person_outline),
                  ),
                ],
                selected: {_tipo},
                onSelectionChanged: (s) => setState(() => _tipo = s.first),
              ),
              if (_tipo == 'pj') ...[
                const SizedBox(height: AppSpacing.sm),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: AppTextField(
                        label: 'CNPJ (opcional)',
                        // C0 (plano 44): o CNPJ novo pode ter letras.
                        hint: '00.000.000/0000-00 ou 12.ABC.345/01DE-35',
                        controller: _cnpj,
                        keyboardType: TextInputType.text,
                      ),
                    ),
                    if (widget.controller.podeConsultarCnpj) ...[
                      const SizedBox(width: AppSpacing.sm),
                      Padding(
                        padding: const EdgeInsets.only(top: AppSpacing.xs),
                        child: Tooltip(
                          message: cnpjValido(_cnpj.text)
                              ? 'Preencher com os dados públicos da Receita'
                              : 'Digite um CNPJ válido para buscar',
                          child: FilledButton.icon(
                            key: const ValueKey('buscar-cnpj'),
                            onPressed: _podeBuscar ? _buscar : null,
                            icon: _buscando
                                ? const SizedBox(
                                    width: 16,
                                    height: 16,
                                    child: CircularProgressIndicator(
                                      strokeWidth: 2,
                                    ),
                                  )
                                : const Icon(Icons.search),
                            label: const Text('Buscar'),
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
                if (_avisoDaBusca != null)
                  faixa(
                    _avisoDaBusca!,
                    context.colors.warningSoft,
                    context.colors.warning,
                    const ValueKey('aviso-busca-cnpj'),
                  ),
                if (consulta != null && consulta.aviso.isNotEmpty)
                  faixa(
                    consulta.aviso,
                    context.colors.warningSoft,
                    context.colors.warning,
                    const ValueKey('aviso-situacao-cnpj'),
                  ),
              ],
              const SizedBox(height: AppSpacing.sm),
              AppTextField(
                label: _tipo == 'pf' ? 'Nome' : 'Nome fantasia',
                controller: _nomeFantasia,
              ),
              if (_tipo == 'pj') ...[
                const SizedBox(height: AppSpacing.sm),
                AppTextField(
                  label: 'Razão social (opcional)',
                  controller: _razaoSocial,
                ),
              ] else ...[
                const SizedBox(height: AppSpacing.sm),
                AppTextField(
                  label: 'CPF (opcional)',
                  hint: '000.000.000-00',
                  controller: _cpf,
                  keyboardType: TextInputType.number,
                ),
              ],
              const SizedBox(height: AppSpacing.sm),
              AppTextField(
                label: 'Ramo de atividade (opcional)',
                controller: _ramo,
              ),
              if (_tipo == 'pj' &&
                  consulta != null &&
                  cartaoDaBusca != null) ...[
                const SizedBox(height: AppSpacing.sm),
                SecaoCartaoCnpj(
                  cartao: cartaoDaBusca,
                  fonte: consulta.fonte,
                  consultadoEm: consulta.consultadoEm,
                  doCache: consulta.doCache,
                ),
                if (consulta.doCache)
                  Align(
                    alignment: Alignment.centerLeft,
                    child: TextButton.icon(
                      key: const ValueKey('atualizar-cnpj'),
                      onPressed: _podeBuscar
                          ? () => _buscar(atualizar: true)
                          : null,
                      icon: const Icon(Icons.refresh, size: 16),
                      label: const Text('Consultar de novo na fonte'),
                    ),
                  ),
              ] else if (_tipo == 'pj' && cartaoGravado != null) ...[
                const SizedBox(height: AppSpacing.sm),
                SecaoCartaoCnpj(
                  cartao: cartaoGravado,
                  fonte: existente!.dados.cartaoFonte,
                  consultadoEm: existente.dados.cartaoConsultadoEm,
                ),
              ],
              secao('Contato'),
              linha([
                AppTextField(label: 'Telefone', controller: _telefone),
                AppTextField(label: 'E-mail', controller: _email),
              ]),
              const SizedBox(height: AppSpacing.sm),
              AppTextField(label: 'Site', controller: _site),
              secao('Endereço'),
              linha([
                AppTextField(label: 'CEP', controller: _cep),
                AppTextField(label: 'Cidade', controller: _cidade),
                AppTextField(label: 'UF', controller: _uf),
              ]),
              const SizedBox(height: AppSpacing.sm),
              AppTextField(label: 'Logradouro', controller: _logradouro),
              const SizedBox(height: AppSpacing.sm),
              linha([
                AppTextField(label: 'Número', controller: _numero),
                AppTextField(label: 'Complemento', controller: _complemento),
                AppTextField(label: 'Bairro', controller: _bairro),
              ]),
              secao('Observações'),
              TextField(
                key: const ValueKey('observacoes-cliente'),
                controller: _observacoes,
                minLines: 2,
                maxLines: 5,
                decoration: const InputDecoration(border: OutlineInputBorder()),
              ),
              if (consulta != null &&
                  consulta.observacoesSugeridas.isNotEmpty) ...[
                CheckboxListTile(
                  key: const ValueKey('incluir-bloco-cnpj'),
                  contentPadding: EdgeInsets.zero,
                  value: _incluirBloco,
                  onChanged: (v) => setState(() => _incluirBloco = v ?? false),
                  title: const Text('Adicionar às observações'),
                  subtitle: const Text(
                    'Dados públicos da Receita, com fonte e data. Só é '
                    'gravado ao salvar.',
                  ),
                ),
                TextField(
                  key: const ValueKey('bloco-observacoes-cnpj'),
                  controller: _blocoObservacoes,
                  enabled: _incluirBloco,
                  minLines: 3,
                  maxLines: 8,
                  decoration: const InputDecoration(
                    border: OutlineInputBorder(),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: _salvando ? null : () => Navigator.of(context).pop(),
          child: const Text('Cancelar'),
        ),
        PrimaryButton(
          label: existente == null ? 'Cadastrar' : 'Salvar',
          expand: false,
          isLoading: _salvando,
          onPressed: _salvando || _buscando ? null : _salvar,
        ),
      ],
    );
  }
}
